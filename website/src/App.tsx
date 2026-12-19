import { type CSSProperties, useEffect, useRef, useState } from "react";
import { actTools, agentApps, features, lookTools, questions, rules, sections, services } from "./content";
import { type GitHub, REPO, useGitHub, VERSION } from "./github";
import { useCurrent, useProgress } from "./hooks";
import { Board } from "./parts/Board";
import { Demo } from "./parts/Demo";
import { Guide } from "./parts/Guide";
import { Hub } from "./parts/Hub";
import { Logo } from "./parts/Logo";
import { Sight } from "./parts/Sight";
import { Wordmark } from "./parts/Wordmark";

const AUTHOR = "https://github.com/TheLunatic1";

function Bar({ sight, setSight }: { sight: boolean; setSight: (on: boolean) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <header className="bar">
      <a href="#top" className="brand" aria-label="AnyGuide, back to the top">
        <Logo size={30} />
        <span>AnyGuide</span>
      </a>
      <nav aria-label="Page" id="nav" className={open ? "open" : ""}>
        {sections.map((s) => (
          <a href={`#${s.id}`} key={s.id} onClick={() => setOpen(false)}>
            {s.name}
          </a>
        ))}
        <a href="#download" className="only-phone" onClick={() => setOpen(false)}>
          Download
        </a>
      </nav>
      <button type="button" role="switch" aria-checked={sight} className="switch" onClick={() => setSight(!sight)}>
        <span>What AnyGuide sees</span>
        <i aria-hidden="true" />
      </button>
      <a href="#download" className="bar-get">
        Download
      </a>
      <button type="button" className="burger" aria-expanded={open} aria-controls="nav" onClick={() => setOpen(!open)}>
        {open ? "Close" : "Menu"}
      </button>
    </header>
  );
}

/** Text that lights up word by word while it is scrolled past. */
function Lit({ text }: { text: string }) {
  const ref = useRef<HTMLParagraphElement>(null);
  useProgress(ref);
  const words = text.split(" ");
  return (
    <p className="lit" ref={ref} style={{ "--n": words.length } as CSSProperties}>
      {words.map((word, i) => (
        <span key={i} style={{ "--i": i } as CSSProperties}>
          {`${word} `}
        </span>
      ))}
    </p>
  );
}

const modes = [
  {
    name: "Show me how",
    text: "A glowing ring shows you where to click. You do every click yourself, so you learn the way and nothing happens behind your back.",
    facts: ["You click", "Never clicks or types"],
  },
  {
    name: "Help me, ask each time",
    text: "AnyGuide clicks and types for you, one step at a time. Before every action it asks, and No is already selected.",
    facts: ["AnyGuide clicks", "Asks before every action"],
  },
  {
    name: "Do it for me",
    text: "Say it once and lean back. AnyGuide opens menus, scrolls and fills empty fields alone, and stops to ask before anything it does not know to be harmless.",
    facts: ["AnyGuide clicks", "Asks before anything risky"],
  },
];

function ModeArt({ mode }: { mode: number }) {
  if (mode === 0)
    return (
      <div className="art art-ring" aria-hidden="true">
        <span>Bold</span>
        <span className="ringed">
          Insert picture
          <em>Click “Insert picture”</em>
        </span>
        <span>Print</span>
      </div>
    );
  if (mode === 1)
    return (
      <div className="art art-ask" aria-hidden="true">
        <p>Allow AnyGuide to type “Garden club” in Subject?</p>
        <div>
          <span>Yes</span>
          <span className="focus">No</span>
        </div>
      </div>
    );
  return (
    <div className="art art-log" aria-hidden="true">
      <p>Opened Paint</p>
      <p>Opened the File menu</p>
      <p>Found “Image properties”</p>
      <p className="now">
        <Logo size={26} /> Asking you before it resizes
      </p>
    </div>
  );
}

const SETUP = `{
  "mcpServers": {
    "anyguide": {
      "command": "C:\\\\Tools\\\\AnyGuide\\\\anyguide.exe",
      "args": ["mcp", "--mode", "teach"]
    }
  }
}`;

const BUILD = `git clone ${REPO}.git
cd anyguide-desktop
cargo build --release --locked`;

function Copy({ text, label, guide }: { text: string; label: string; guide?: string }) {
  const [said, setSaid] = useState("");
  useEffect(() => {
    if (!said) return;
    const wait = setTimeout(() => setSaid(""), 2500);
    return () => clearTimeout(wait);
  }, [said]);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setSaid("Copied");
    } catch {
      setSaid("Select the text to copy it");
    }
  };
  return (
    <button type="button" className="copy" data-guide={guide} onClick={copy}>
      <span aria-live="polite">{said || label}</span>
    </button>
  );
}

function Agents() {
  const [act, setAct] = useState(false);
  const all = [...lookTools, ...actTools];
  const count = act ? all.length : lookTools.length;
  return (
    <section id="agents" className="amber">
      <div className="split">
        <h2>Your own AI agent can point, too</h2>
        <p>
          AnyGuide is also an MCP server, the common way to give tools to AI agents. Open Settings, then Connect AI
          apps, and press Connect. You decide how far it goes, and the agent cannot change that through AnyGuide.
        </p>
      </div>
      <ul className="apps" aria-label="Apps that connect with one click">
        {agentApps.map((app) => (
          <li key={app}>{app}</li>
        ))}
      </ul>
      <div className="agent-grid">
        <div className="tools">
          <div className="pick" role="group" aria-label="What agents may do">
            <button type="button" aria-pressed={!act} onClick={() => setAct(false)}>
              Only show me
            </button>
            <button type="button" aria-pressed={act} onClick={() => setAct(true)}>
              Act for me too
            </button>
          </div>
          <p aria-live="polite">
            <b>{count}</b> tools
          </p>
          <ul>
            {all.map((tool, i) => (
              <li key={tool} className={i < count ? "" : "off"}>
                {tool}
              </li>
            ))}
          </ul>
        </div>
        <div className="code">
          <h3>Or set it up by hand</h3>
          <pre tabIndex={0}>
            <code>{SETUP}</code>
          </pre>
          <div className="row">
            <Copy text={SETUP} label="Copy setup" guide="copy-setup" />
            <a href={`${REPO}/blob/main/docs/MCP.md`}>Read the MCP guide</a>
          </div>
          <p>
            Connected agents ask you themselves. Make sure yours does, or add <code>"--ask"</code> so that AnyGuide
            asks too.
          </p>
        </div>
      </div>
    </section>
  );
}

function Safety() {
  const now = useCurrent(".rules li");
  return (
    <section id="safety" className="safety">
      <div className="safety-head">
        <h2>Rules an AI cannot switch off</h2>
        <p>They are in the program itself, not in a request to the AI.</p>
        <p className="count" aria-hidden="true">
          <b>{now + 1}</b> / {rules.length}
        </p>
        <a className="button ghost" href={`${REPO}#safety-rules`}>
          Read all the rules
        </a>
      </div>
      <ol className="rules">
        {rules.map((r, i) => (
          <li key={r.name} className={i === now ? "now" : ""}>
            <h3>{r.name}</h3>
            <p>{r.text}</p>
          </li>
        ))}
      </ol>
    </section>
  );
}

function Source({ git }: { git: GitHub }) {
  return (
    <section id="source">
      <div className="split">
        <h2>Nothing hidden: read every line</h2>
        <p>AnyGuide is open source under Apache 2.0. Look at how it works, report a problem, or help build it.</p>
      </div>
      <div className="mosaic">
        <a className="m-wide m-dark" href={REPO} data-guide="repo">
          <span>Source code on GitHub</span>
          <b>TheLunatic1 / anyguide-desktop</b>
        </a>
        <a className="m-amber" href={REPO}>
          <span>{git.stars ? "Stars on GitHub" : "Like it?"}</span>
          <b>{git.stars || "Give it a star"}</b>
        </a>
        <a href={`${REPO}/commits/main`}>
          <span>Last change</span>
          <b>{git.changed ?? "See the history"}</b>
        </a>
        <a href={`${REPO}/blob/main/src/act.rs`}>
          <span>The safety rules, in code</span>
          <b>src/act.rs</b>
        </a>
        <a href={`${REPO}/blob/main/LICENSE`}>
          <span>License</span>
          <b>Apache 2.0</b>
        </a>
        <a href={`${REPO}/issues`}>
          <span>Found a bug?</span>
          <b>Open an issue</b>
        </a>
        <a href={`${REPO}/blob/main/CONTRIBUTING.md`}>
          <span>Want to help?</span>
          <b>Contribute</b>
        </a>
        <a className="m-wide" href={AUTHOR}>
          <span>Made by</span>
          <b>Salman Toha</b>
        </a>
        <div className="m-wide">
          <span>Written in</span>
          <b>Rust, for Windows</b>
        </div>
      </div>
    </section>
  );
}

function Download({ git }: { git: GitHub }) {
  const [release, ...older] = git.releases;
  const none = git.state === "none";
  return (
    <section id="download" className="download">
      <div className="split">
        <h2>{release ? `Get AnyGuide ${release.version}` : "Get AnyGuide"}</h2>
        <p role="status">
          {release
            ? `${release.early ? "Test version" : "Newest version"}, released on ${release.date}. For 64-bit Windows.`
            : none
              ? `Version ${VERSION} is being finished, so there is no download yet. You can already build it from the source code.`
              : `Version ${VERSION}, for 64-bit Windows. Every download is on GitHub.`}
        </p>
      </div>
      <div className="files">
        {release?.setup && (
          <a className="file first" href={release.setup.url}>
            <b>Installer</b>
            <span>Adds AnyGuide to your Start menu. You do not need administrator rights.</span>
            <em>Download .msi, {release.setup.megabytes} MB</em>
          </a>
        )}
        {release?.portable && (
          <a className="file" href={release.portable.url}>
            <b>Standalone</b>
            <span>Nothing to install. Save it in any folder and double-click it.</span>
            <em>Download .exe, {release.portable.megabytes} MB</em>
          </a>
        )}
        {!release?.setup && !release?.portable && (
          <a className="file first" href={none ? REPO : (release?.url ?? `${REPO}/releases`)}>
            <b>{none ? "Hear about the first version" : "Downloads on GitHub"}</b>
            <span>
              {none
                ? "On GitHub, choose Watch, then Custom, then Releases. You get a message when it is out."
                : "An installer and a standalone program."}
            </span>
            <em>{none ? "Open the repository" : "Open the releases page"}</em>
          </a>
        )}
        <div className="file build">
          <b>Build it yourself</b>
          <span>You need Windows, Rust and the Visual Studio C++ Build Tools.</span>
          <pre tabIndex={0}>
            <code>{BUILD}</code>
          </pre>
          <Copy text={BUILD} label="Copy commands" />
        </div>
      </div>
      {release && (
        <p className="small">
          <a href={release.url}>What is new in {release.version}</a>.{" "}
          {older.length > 0 && (
            <>
              Other versions:{" "}
              {older.slice(0, 4).map((r, i) => (
                <span key={r.version}>
                  {i > 0 && ", "}
                  <a href={r.url}>{r.version}</a>
                </span>
              ))}
              .{" "}
            </>
          )}
          Windows may warn you about an unknown publisher, because the program is not signed yet.
        </p>
      )}
      <p className="early">
        <b>This is an early version.</b> So far, the built-in AI has been tested only with simulated models. Expect
        mistakes, and use “Show me how” or “Help me” for anything important.
      </p>
    </section>
  );
}

export function App() {
  const git = useGitHub();
  const [sight, setSight] = useState(false);
  const release = git.releases[0];
  return (
    <>
      <a className="skip" href="#main">
        Skip to the page
      </a>
      <Bar sight={sight} setSight={setSight} />
      <main id="main" tabIndex={-1}>
        <section className="hero" id="top">
          <Wordmark />
          <div className="hero-row">
            <h1>Shows you where to click in any Windows app</h1>
            <div>
              <p>
                Say what you want to do in your own words, and a glowing ring points the way. Or let AnyGuide do the
                clicking. Free and open source.
              </p>
              <div className="row">
                <a className="button" href="#download" data-guide="get">
                  Get AnyGuide
                </a>
                <a className="button ghost" href="#try">
                  Try it here
                </a>
              </div>
              <p className="version">
                {release ? `Newest version: ${release.version}, ${release.date}` : `Version ${VERSION}`} · Windows ·
                Apache 2.0
              </p>
            </div>
          </div>
        </section>

        <section id="try" className="panel">
          <div className="split">
            <h2>Try it right here</h2>
            <p>
              This copy of AnyGuide has its steps written in advance. In the real app, the AI you choose works them
              out, in whatever app you have open.
            </p>
          </div>
          <Demo />
        </section>

        <section className="say">
          <Lit text="You know what you want to do. You just can’t find the button. AnyGuide looks at the window in front of you, finds the right one, puts a ring around it, and waits while you click. Then it shows you the next." />
        </section>

        <section id="modes" className="modes-section">
          <h2>You choose how much it may do</h2>
          {modes.map((m, i) => (
            <article className={`mode mode-${i}`} key={m.name}>
              <div>
                <h3>{m.name}</h3>
                <p>{m.text}</p>
                <ul>
                  {m.facts.map((f) => (
                    <li key={f}>{f}</li>
                  ))}
                </ul>
              </div>
              <ModeArt mode={i} />
            </article>
          ))}
        </section>

        <section id="features" className="dark">
          <div className="split">
            <h2>Everything it can do</h2>
            <p>
              Browsers, office programs, settings, drawing tools: if it is a window on your screen, AnyGuide can look
              for the button.
            </p>
          </div>
          <div className="rows">
            {features.map((f, i) => (
              <details key={f.name} open={i === 0}>
                <summary>
                  <h3>{f.name}</h3>
                  <span className="tags">
                    {f.tags.map((t) => (
                      <span key={t}>{t}</span>
                    ))}
                  </span>
                  <i aria-hidden="true" />
                </summary>
                <p>{f.text}</p>
              </details>
            ))}
          </div>
          <div id="screens" className="screens">
            <div className="split">
              <h2>The whole app, from above</h2>
              <p>Real screens of AnyGuide, with made-up keys and settings. Pick one to see it in full size.</p>
            </div>
            <Board />
          </div>
        </section>

        <section id="ai">
          <div className="split">
            <h2>Bring any AI, or a free one on your PC</h2>
            <p>
              AnyGuide knows {services.length} services by name, and works with any other server that speaks like
              OpenAI’s.
            </p>
          </div>
          <Hub />
        </section>

        <Agents />
        <Safety />

        <section id="questions" className="questions">
          <h2>Good to know</h2>
          <div className="rows">
            {questions.map((q) => (
              <details key={q.q}>
                <summary>
                  <h3>{q.q}</h3>
                  <i aria-hidden="true" />
                </summary>
                <p>{q.a}</p>
              </details>
            ))}
          </div>
        </section>

        <Source git={git} />
        <Download git={git} />
      </main>

      <footer>
        <p className="foot-big">Never hunt for a button again.</p>
        <div className="foot-row">
          <p>
            AnyGuide is made by <a href={AUTHOR}>Salman Toha</a>, who also makes{" "}
            <a href="https://glyph.nratlabs.com/">Glyph</a>, a desktop SSH client.
          </p>
          <nav aria-label="More">
            <a href={REPO}>GitHub</a>
            <a href={`${REPO}/releases`}>Releases</a>
            <a href={`${REPO}#privacy`}>Privacy</a>
            <a href={`${REPO}/security/policy`}>Report a security problem</a>
            <a href="/licenses.txt">Licenses</a>
          </nav>
        </div>
        <p className="small">
          This site sets no cookies and does not track you. Your browser asks GitHub for the newest version. Product
          names belong to their owners.
        </p>
      </footer>

      <Guide />
      {sight && <Sight />}
    </>
  );
}
