import "@fontsource-variable/archivo/wdth.css";
import "@fontsource-variable/atkinson-hyperlegible-next";
import "@fontsource-variable/literata/opsz.css";
import "@fontsource-variable/literata/opsz-italic.css";
import "@fontsource/courier-prime/400.css";
import "@fontsource/courier-prime/700.css";
import { render } from "preact";
import { App } from "./App";
import "./style.css";
import { applyTheme, cachedTheme } from "./theme";

applyTheme(cachedTheme());

render(<App />, document.getElementById("app")!);

// Makes the app installable. Skipped in the dev server and inside the browser extension.
if (import.meta.env.PROD && "serviceWorker" in navigator && location.protocol.startsWith("http")) {
  navigator.serviceWorker.register("./sw.js").catch(() => {});
}
