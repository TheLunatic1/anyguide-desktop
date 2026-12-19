// Puts the finished page into dist/index.html, so that it can be read before
// (or without) JavaScript, and by search engines.
import { readFileSync, rmSync, writeFileSync } from "node:fs";
import { render } from "./.server/server.js";

const file = "dist/index.html";
const html = readFileSync(file, "utf8");
if (!html.includes("<!--page-->")) throw new Error("No place for the page in dist/index.html");
writeFileSync(file, html.replace("<!--page-->", () => render()));
rmSync(".server", { recursive: true });

// The licenses of what the site is made with.
const used = ["@fontsource-variable/anybody", "@fontsource-variable/instrument-sans", "react", "react-dom"];
const licenses = used.map((name) => `${name}\n\n${readFileSync(`node_modules/${name}/LICENSE`, "utf8")}`);
writeFileSync("dist/licenses.txt", licenses.join(`\n\n${"-".repeat(72)}\n\n`));
