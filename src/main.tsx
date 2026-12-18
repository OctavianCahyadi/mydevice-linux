import React from "react";
import ReactDOM from "react-dom/client";
import { AuthGate } from "./components/AuthGate";
import { setApiLanguage } from "./api";
import { applyAppearance, loadSettings } from "./utils/settings";
import "./index.css";

// Apply the saved look and language before the first paint and the first request.
const initialSettings = loadSettings();
applyAppearance(initialSettings);
setApiLanguage(initialSettings.language);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <AuthGate initialSettings={initialSettings} />
  </React.StrictMode>
);
