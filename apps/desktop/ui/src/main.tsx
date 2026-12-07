/** esbuild entry: Solid app を #root にマウント */
import { render } from "@solidjs/web";
import App from "./App";
import AppearancePanel from "./shell/components/AppearancePanel";

const root = document.getElementById("root");
if (!root) throw new Error("#root not found");
render(() => window.__GFP_APPEARANCE_WINDOW__ ? <AppearancePanel /> : <App />, root);
