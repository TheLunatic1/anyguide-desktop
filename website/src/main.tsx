import "@fontsource-variable/anybody/wdth.css";
import "@fontsource-variable/instrument-sans/wght.css";
import "./style.css";
import { createRoot, hydrateRoot } from "react-dom/client";
import { App } from "./App";

document.documentElement.classList.add("js");
const root = document.getElementById("root")!;
if (root.firstElementChild) hydrateRoot(root, <App />);
else createRoot(root).render(<App />);
