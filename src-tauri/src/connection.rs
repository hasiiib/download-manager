//! Watches the internet connection. When it drops, running downloads are
//! paused instead of failing, and they carry on once it is back. On mobile data
//! nothing starts or carries on by itself.

use crate::{downloads, media, metered, state::AppState};
use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr, TcpStream},
    sync::{atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering}, mpsc},
    time::Duration,
};
use tauri::{AppHandle, Manager};

const UNKNOWN: u8 = 0;
const ONLINE: u8 = 1;
const OFFLINE: u8 = 2;
static STATE: AtomicU8 = AtomicU8::new(UNKNOWN);
/// The connection worked before and is gone now.
static OUTAGE: AtomicBool = AtomicBool::new(false);
/// The connection is mobile data or marked as metered.
static METERED: AtomicBool = AtomicBool::new(false);
/// How many looks have found a working connection.
static GOOD_LOOKS: AtomicU64 = AtomicU64::new(0);
/// Paused downloads carry on once `GOOD_LOOKS` is past this.
static CARRY_ON_AFTER: AtomicU64 = AtomicU64::new(0);

/// `None` until the first looks are done.
pub fn is_online() -> Option<bool> {
    match STATE.load(Ordering::Acquire) { ONLINE => Some(true), OFFLINE => Some(false), _ => None }
}

/// True while a connection that worked before is down. Stays false on networks
/// where the test servers were never reachable, so nothing is held back there.
pub fn is_out() -> bool { OUTAGE.load(Ordering::Acquire) }

/// True on mobile data, where only the user starts downloads.
pub fn is_metered() -> bool { METERED.load(Ordering::Acquire) }

fn may_carry_on() -> bool {
    is_online() == Some(true) && !is_metered() && GOOD_LOOKS.load(Ordering::Acquire) > CARRY_ON_AFTER.load(Ordering::Acquire)
}

/// One failed look can be a hiccup, so it takes this many to be offline.
const MISSES: u8 = 2;

#[derive(Default)]
struct Watch {
    state: u8,
    misses: u8,
    /// Looks in a row without an answer.
    unanswered: u8,
    /// How many of the last of those still saw data arrive.
    with_data: u8,
    /// The test servers can be reached on this network.
    reached: bool,
}

impl Watch {
    /// `reachable`: a test server answered. `receiving`: a download got data
    /// since the last look.
    fn look(&mut self, reachable: bool, receiving: bool) {
        if reachable {
            *self = Self { state: ONLINE, reached: true, ..Self::default() };
            return;
        }
        self.unanswered = self.unanswered.saturating_add(1);
        // On the first look without an answer the data may be from before the connection went.
        if receiving && self.unanswered > 1 {
            self.state = ONLINE;
            self.misses = 0;
            self.with_data = self.with_data.saturating_add(1);
            // Data keeps coming, so this network blocks the test servers and
            // their silence says nothing about the connection.
            if self.with_data > 1 { self.reached = false; }
        } else {
            self.with_data = 0;
            self.misses = self.misses.saturating_add(1);
            if self.misses >= MISSES { self.state = OFFLINE; }
        }
    }

    fn outage(&self) -> bool { self.state == OFFLINE && self.reached }
}

pub fn watch(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut watch = Watch::default();
        let mut before = BTreeMap::new();
        loop {
            let reachable = online();
            let now = app.try_state::<AppState>().map(|state| received(&state)).unwrap_or_default();
            watch.look(reachable, grew(&before, &now));
            before = now;
            OUTAGE.store(watch.outage(), Ordering::Release);
            // Before the connection counts as working, so nothing carries on too early.
            let address = metered::local_address();
            // Without an answer the kind of network is unknown, so the last one stays.
            if watch.misses == 0 { METERED.store(metered::is_metered(), Ordering::Release); }
            let changed = STATE.swap(watch.state, Ordering::AcqRel) != watch.state;
            // From here the next working look is enough.
            if changed && watch.state == OFFLINE { CARRY_ON_AFTER.store(GOOD_LOOKS.load(Ordering::Acquire), Ordering::Release); }
            if watch.state == ONLINE { GOOD_LOOKS.fetch_add(1, Ordering::AcqRel); }
            if changed {
                crate::tray::connection_changed(&app);
                let _ = tauri::Emitter::emit(&app, "connection", watch.state == ONLINE);
            }
            // Look again sooner while nothing answers, so changes show quickly.
            if !reachable { std::thread::sleep(Duration::from_secs(3)); continue; }
            // At once when this computer moves to another network.
            for _ in 0..5 {
                std::thread::sleep(Duration::from_secs(2));
                if metered::local_address() != address { break; }
            }
        }
    });
}

/// True when one of a few well-known public servers answers. Raw addresses,
/// so a broken DNS server alone does not count as being offline.
fn online() -> bool {
    const FIRST: &str = "1.1.1.1:443";
    const OTHERS: [&str; 4] = ["8.8.8.8:443", "9.9.9.9:443", "208.67.222.222:443", "[2606:4700:4700::1111]:443"];
    fn answers(host: &str) -> bool {
        host.parse::<SocketAddr>().is_ok_and(|address| TcpStream::connect_timeout(&address, Duration::from_millis(2500)).is_ok())
    }
    if answers(FIRST) { return true; }
    let (sender, results) = mpsc::channel();
    for host in OTHERS {
        let sender = sender.clone();
        std::thread::spawn(move || { let _ = sender.send(answers(host)); });
    }
    drop(sender);
    results.iter().any(|answered| answered)
}

/// How much each running download has received from the internet so far.
fn received(state: &AppState) -> BTreeMap<String, u64> {
    let mut bytes: BTreeMap<String, u64> = state.downloads.lock().map(|entries| entries.values()
        .filter(|item| item.status == "active" && !is_local(&item.source))
        .map(|item| (item.gid.clone(), item.completed_length)).collect()).unwrap_or_default();
    if let Ok(jobs) = state.media.jobs.lock() {
        bytes.extend(jobs.values().filter(|job| job.status == "downloading").map(|job| (format!("media:{}", job.id), job.downloaded_bytes)));
    }
    bytes
}

fn grew(before: &BTreeMap<String, u64>, now: &BTreeMap<String, u64>) -> bool {
    now.iter().any(|(id, bytes)| before.get(id).is_some_and(|old| bytes > old))
}

/// A link to this computer or the local network, which works without internet.
pub fn is_local(source: &str) -> bool {
    let Ok(url) = url::Url::parse(source) else { return false };
    match url.host() {
        Some(url::Host::Ipv4(ip)) => is_local_address(ip.into()),
        Some(url::Host::Ipv6(ip)) => is_local_address(ip.into()),
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            // ftp:// and sftp:// links keep their address as text.
            name.parse::<IpAddr>().map(is_local_address)
                .unwrap_or_else(|_| !name.contains('.') || [".local", ".lan", ".localhost", ".internal", ".home.arpa"].iter().any(|end| name.ends_with(end)))
        }
        None => false,
    }
}

fn is_local_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

/// The error is one that a missing connection causes, not an answer from a server.
fn looks_disconnected(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    // The engine gives up with "No URI available" once no connection could be made.
    ["no uri available", "name resolution", "resolve", "unreachable", "no route to host", "failed to connect", "failed to establish", "network problem",
        "timed out", "timeout", "failed to receive data", "failed to send data", "reset by peer", "connection aborted", "network is down", "getaddrinfo"]
        .iter().any(|sign| error.contains(sign))
}

/// Whether a download failed because the internet is gone. Takes a moment, as
/// it may have to look.
pub fn caused_by_outage(source: &str, error: &str) -> bool {
    if is_local(source) || !looks_disconnected(error) { return false; }
    if is_online() == Some(false) { return true; }
    if online() { return false; }
    // The regular look hasn't noticed yet and may even have just succeeded, so
    // wait for the one after it.
    CARRY_ON_AFTER.store(GOOD_LOOKS.load(Ordering::Acquire) + 1, Ordering::Release);
    true
}

/// Why downloads are kept back. Ordered by what the user should hear about last.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Reason { NoInternet, MobileData }

/// Pauses downloads when the connection goes or turns into mobile data, and
/// continues them on an ordinary connection.
#[derive(Default)]
pub struct Keeper { out: bool, metered: bool, told: Option<Reason> }

impl Keeper {
    /// Returns how many downloads are kept back and why, when that is news.
    pub async fn tick(&mut self, state: &AppState) -> Option<(usize, Reason)> {
        let (out, metered) = (is_out(), is_metered());
        // Once each time: whatever the user starts after that is left to run.
        if out && !self.out || metered && !self.metered {
            if let Err(error) = downloads::pause_for_outage(state).await {
                eprintln!("Could not pause downloads: {error}");
                return None;
            }
            media::pause_for_outage(state);
        }
        (self.out, self.metered) = (out, metered);
        let waiting = waiting(state);
        if waiting == 0 { self.told = None; return None; }
        if may_carry_on() {
            downloads::resume_after_outage(state).await;
            media::resume_after_outage(state);
            return None;
        }
        let reason = if metered && is_online() == Some(true) { Reason::MobileData } else { Reason::NoInternet };
        downloads::set_waiting_reason(state, reason == Reason::MobileData);
        media::set_waiting_reason(state, reason == Reason::MobileData);
        if self.told >= Some(reason) { return None; }
        self.told = Some(reason);
        Some((waiting, reason))
    }
}

/// How many downloads are paused until the internet is back.
pub fn waiting(state: &AppState) -> usize {
    let files = state.downloads.lock().map(|entries| entries.values().filter(|item| item.waits_for_internet()).count()).unwrap_or(0);
    let videos = state.media.jobs.lock().map(|jobs| jobs.values().filter(|job| job.waits_for_internet()).count()).unwrap_or(0);
    files + videos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_missed_look_is_not_an_outage() {
        let mut watch = Watch::default();
        watch.look(true, false);
        watch.look(false, false);
        assert_eq!((watch.state, watch.outage()), (ONLINE, false));
        watch.look(false, false);
        assert_eq!((watch.state, watch.outage()), (OFFLINE, true));
        watch.look(true, false);
        assert_eq!((watch.state, watch.outage()), (ONLINE, false));
    }

    #[test]
    fn data_from_just_before_the_drop_does_not_hide_it() {
        let mut watch = Watch::default();
        watch.look(true, true);
        // The list of downloads can be a moment behind, so even the second look may see some.
        for receiving in [true, true, false, false] { watch.look(false, receiving); }
        assert_eq!((watch.state, watch.outage()), (OFFLINE, true));
    }

    #[test]
    fn a_network_that_blocks_the_test_servers_never_pauses_downloads() {
        let mut watch = Watch::default();
        for _ in 0..3 { watch.look(false, false); }
        assert_eq!((watch.state, watch.outage()), (OFFLINE, false));
        watch.look(false, true);
        assert_eq!(watch.state, ONLINE);
        // Also when moving there from a network that doesn't.
        watch.look(true, false);
        for _ in 0..3 { watch.look(false, true); }
        assert_eq!(watch.state, ONLINE);
        // The download stalls for a while.
        for _ in 0..3 { watch.look(false, false); }
        assert!(!watch.outage());
    }

    #[test]
    fn only_new_data_counts_as_receiving() {
        let map = |pairs: &[(&str, u64)]| pairs.iter().map(|(id, bytes)| (id.to_string(), *bytes)).collect::<BTreeMap<_, _>>();
        assert!(grew(&map(&[("a", 5)]), &map(&[("a", 6)])));
        assert!(!grew(&map(&[("a", 5)]), &map(&[("a", 5)])));
        // Just resumed, with the part that was there already.
        assert!(!grew(&map(&[]), &map(&[("b", 900)])));
    }

    #[test]
    fn local_links_work_without_internet() {
        for link in ["http://localhost:8000/a", "http://192.168.1.5/a.zip", "ftp://10.0.0.2/a", "http://nas/a", "http://nas.local/a", "http://[::1]/a"] {
            assert!(is_local(link), "{link}");
        }
        for link in ["https://example.com/a", "http://1.1.1.1/a", "ftp://8.8.8.8/a", "magnet:?xt=urn:btih:abc", "/home/me/a.torrent"] {
            assert!(!is_local(link), "{link}");
        }
    }

    #[test]
    fn server_answers_are_not_connection_errors() {
        for error in ["No URI available.", "Name resolution for example.com failed:No address returned", "Failed to connect to the host 1.1.1.1, cause: Network is unreachable", "Timeout.",
            "ERROR: Unable to download API page: Failed to resolve 'www.youtube.com' ([Errno -3] Temporary failure in name resolution)"] {
            assert!(looks_disconnected(error), "{error}");
        }
        for error in ["Resource not found", "The response status is not successful. status=503", "No space left on device", "ERROR: HTTP Error 403: Forbidden"] {
            assert!(!looks_disconnected(error), "{error}");
        }
    }
}
