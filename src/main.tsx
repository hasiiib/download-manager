import { getCurrentWindow } from "@tauri-apps/api/window";
import React, { Component, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import App, { applyTheme } from "./App";
import { DropBox } from "./DropBox";
import { ExtensionSetup } from "./ExtensionSetup";
import { PromptWindow } from "./PromptWindow";
import "@fontsource-variable/inter";
import "./style.css";

const saved = localStorage.getItem("namao-theme");
applyTheme(saved === "light" || saved === "dark" ? saved : "system");

document.documentElement.classList.toggle("glass", !navigator.userAgent.includes("Linux"));

/** Shows what went wrong instead of an empty window, with a way back. */
class Recover extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };
  static getDerivedStateFromError(error: Error) { return { error }; }
  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="boot">
        <h1>Something went wrong in Namao's window</h1>
        <p className="muted">{this.state.error.message}</p>
        <p className="muted">Your downloads keep running.</p>
        <div className="button-row" style={{ justifyContent: "center" }}>
          <button className="primary" onClick={() => location.reload()}>Reload the window</button>
        </div>
      </div>
    );
  }
}

const label = getCurrentWindow().label;
const root = label === "drop" ? <DropBox /> : label === "catch" ? <PromptWindow /> : label === "setup" ? <ExtensionSetup /> : <App />;

createRoot(document.getElementById("root")!).render(
  <React.StrictMode><Recover>{root}</Recover></React.StrictMode>,
);
