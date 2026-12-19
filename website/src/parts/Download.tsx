import { type RefObject, useEffect, useState, useSyncExternalStore } from "react";
import { type File, type GitHub, REPO, type Release, VERSION } from "../github";
import { Copy } from "./Copy";

type System = "windows" | "macos" | "linux";
const names: Record<System, string> = { windows: "Windows", macos: "macOS", linux: "Linux" };

const BUILD = `git clone ${REPO}.git
cd anyguide-desktop
cargo build --release --locked`;

/** The system of this device, or "phone". Windows if it is something else. */
function detect(): System | "phone" {
  const agent = navigator.userAgent;
  // An iPad says that it is a Mac, but no Mac has a touch screen.
  if (/Android|iPhone|iPad|iPod/.test(agent) || (/Mac/.test(agent) && navigator.maxTouchPoints > 1)) return "phone";
  if (/Mac/.test(agent)) return "macos";
  return /Linux/.test(agent) ? "linux" : "windows";
}

const never = () => () => {};

function Item({ file, name, text, first }: { file: File; name: string; text: string; first?: boolean }) {
  return (
    <li>
      <div>
        <h4>{name}</h4>
        <p>{text}</p>
      </div>
      <a className={first ? "button" : "button ghost"} href={file.url}>
        Download {file.megabytes} MB
      </a>
    </li>
  );
}

function Older({ releases }: { releases: Release[] }) {
  const ready = releases.filter((r) => r.setup || r.portable);
  if (!ready.length) return null;
  return (
    <details>
      <summary>
        <h4>Other versions</h4>
        <i aria-hidden="true" />
      </summary>
      <ul className="older">
        {ready.map((r) => (
          <li key={r.version}>
            <span>
              {r.version}
              {r.early && " (test version)"}, {r.date}
            </span>
            {r.setup && <a href={r.setup.url}>Installer</a>}
            {r.portable && <a href={r.portable.url}>Standalone</a>}
          </li>
        ))}
      </ul>
    </details>
  );
}

function Windows({ git }: { git: GitHub }) {
  const [release, ...older] = git.releases;
  const ready = release?.setup || release?.portable;
  return (
    <>
      <h3>{ready ? `AnyGuide ${release.version}` : `AnyGuide ${VERSION}`}</h3>
      <p role="status">
        {ready && `${release.early ? "Test version" : "Newest version"}, ${release.date}. For 64-bit Windows.`}
        {!ready && git.state === "loading" && "Looking for the newest version…"}
        {!ready && git.state === "failed" && "The list of files could not be loaded. Check your connection and open this page again."}
        {!ready && (git.state === "none" || git.state === "found") &&
          "The first version is not out yet. The installer and the standalone program will be here when it is."}
      </p>
      {ready && (
        <ul className="items">
          {release.setup && (
            <Item file={release.setup} first name="Installer" text="Adds AnyGuide to your Start menu. You do not need administrator rights." />
          )}
          {release.portable && (
            <Item file={release.portable} first={!release.setup} name="Standalone" text="One file, nothing to install. Save it in any folder and double-click it." />
          )}
        </ul>
      )}
      {ready && (
        <p className="small">
          Windows may warn you about an unknown publisher, because the program is not signed yet.{" "}
          <a href={release.url}>What is new in {release.version}</a>
        </p>
      )}
      {git.state === "failed" && (
        <p className="small">
          You can also find the files <a href={`${REPO}/releases`}>on GitHub</a>.
        </p>
      )}
      <Older releases={older} />
      <details>
        <summary>
          <h4>Build it yourself</h4>
          <i aria-hidden="true" />
        </summary>
        <p>You need Windows, Rust and the Visual Studio C++ Build Tools.</p>
        <pre tabIndex={0}>
          <code>{BUILD}</code>
        </pre>
        <Copy text={BUILD} label="Copy commands" />
      </details>
    </>
  );
}

/** Every download in one window, with the visitor's own system first. */
export function Download({ git, window: ref }: { git: GitHub; window: RefObject<HTMLDialogElement | null> }) {
  const device = useSyncExternalStore(never, detect, () => "windows" as const);
  const own: System = device === "phone" ? "windows" : device;
  const [picked, setPicked] = useState<System>();
  const system = picked ?? own;
  const order = [own, ...(Object.keys(names) as System[]).filter((s) => s !== own)];

  // A link that ends in #download opens this window.
  useEffect(() => {
    const check = () => {
      if (location.hash === "#download" && !ref.current?.open) ref.current?.showModal();
    };
    check();
    addEventListener("hashchange", check);
    return () => removeEventListener("hashchange", check);
  }, [ref]);

  return (
    <dialog
      ref={ref}
      className="downloads"
      aria-labelledby="downloads-title"
      onClick={(e) => e.target === e.currentTarget && ref.current?.close()}
      // So that the same link opens the window again.
      onClose={() => location.hash === "#download" && history.replaceState(null, "", location.pathname)}
    >
      <div>
        <header>
          <h2 id="downloads-title">Download</h2>
          <button type="button" onClick={() => ref.current?.close()}>
            Close
          </button>
        </header>
        <div className="systems" role="group" aria-label="Your system">
          {order.map((s) => (
            <button type="button" key={s} aria-pressed={s === system} onClick={() => setPicked(s)}>
              {names[s]}
            </button>
          ))}
        </div>
        <div className="system">
          {device === "phone" && <p className="note">AnyGuide runs on a Windows PC, not on a phone or tablet. Open this page on your PC.</p>}
          {system === "windows" ? (
            <Windows git={git} />
          ) : (
            <>
              <h3>Not available for {names[system]}</h3>
              <p>
                AnyGuide finds buttons with a part of Windows that {names[system]} does not have, so today it works only on
                Windows. If that changes, the download will be here.
              </p>
              <button type="button" className="button ghost" onClick={() => setPicked("windows")}>
                Show the Windows version
              </button>
            </>
          )}
        </div>
      </div>
    </dialog>
  );
}
