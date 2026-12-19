import { readFileSync } from "node:fs";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// The app's own version, so that the site never needs to be edited for it.
const cargo = readFileSync(new URL("../Cargo.toml", import.meta.url), "utf8");
const version = /^version = "([^"]+)"/m.exec(cargo)?.[1];
if (!version) throw new Error("No version in ../Cargo.toml");

// Where the site lives. Set SITE_URL on the host if the address changes.
const site = (process.env.SITE_URL || "https://anyguide.nratlabs.com").replace(/\/+$/, "");

export default defineConfig({
  plugins: [
    react(),
    { name: "site-url", transformIndexHtml: (html) => html.replaceAll("%SITE%", site) },
  ],
  define: { __VERSION__: JSON.stringify(version) },
});
