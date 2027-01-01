#!/usr/bin/env bash
# Describe a release for Namao's update check, in the same shape as GitHub's API.
# Usage: scripts/release-info.sh <version> <owner/repository> <folder with the installers>
set -euo pipefail
version=$1 repository=$2 folder=$3
page="https://github.com/$repository/releases"

for name in Namao-macOS.dmg Namao-Windows-setup.exe Namao-Linux.deb; do
  sum=$(sha256sum "$folder/$name")
  jq -n --arg name "$name" --arg url "$page/download/v$version/$name" --arg digest "sha256:${sum%% *}" \
    --argjson size "$(stat -c %s "$folder/$name")" \
    '{name: $name, size: $size, browser_download_url: $url, digest: $digest}'
done | jq -s --arg tag "v$version" --arg page "$page/tag/v$version" --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  --rawfile notes .github/release-notes.md \
  '{tag_name: $tag, html_url: $page, published_at: $date, body: $notes, assets: .}'
