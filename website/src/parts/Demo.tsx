import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Logo } from "./Logo";

type Mode = "teach" | "help" | "do";
type Target = "pdf" | "view" | "zoom" | "file" | "print";

interface Step {
  target: Target;
  name: string;
  /** AnyGuide knows that this is harmless, so "Do it for me" does not ask. */
  free?: boolean;
}

const tasks: { ask: string; steps: Step[]; end: string }[] = [
  { ask: "Save this letter as a PDF", steps: [{ target: "pdf", name: "Export as PDF" }], end: "The letter is saved as a PDF." },
  {
    ask: "Make the text bigger",
    steps: [
      { target: "view", name: "View", free: true },
      { target: "zoom", name: "Zoom in", free: true },
    ],
    end: "The text is bigger now.",
  },
  {
    ask: "Print this",
    steps: [
      { target: "file", name: "File", free: true },
      { target: "print", name: "Print" },
    ],
    end: "The letter is on its way to the printer.",
  },
];

const modes: { id: Mode; name: string; text: string }[] = [
  { id: "teach", name: "Show me how", text: "AnyGuide points. You do every click." },
  { id: "help", name: "Help me, ask each time", text: "It clicks for you, and asks before each step." },
  { id: "do", name: "Do it for me", text: "It works alone, and asks before anything risky." },
];

type Phase = "idle" | "run" | "done" | "stopped";
const still = typeof window === "undefined" ? useEffect : useLayoutEffect;

/** A small copy of AnyGuide and a letter app, with the steps written in advance. */
export function Demo() {
  const [task, setTask] = useState(0);
  const [mode, setMode] = useState<Mode>("teach");
  const [phase, setPhase] = useState<Phase>("idle");
  const [at, setAt] = useState(0);
  const [allowed, setAllowed] = useState(false);
  const [menu, setMenu] = useState<"file" | "view">();
  const [zoom, setZoom] = useState(false);
  const [box, setBox] = useState<{ left: number; top: number; width: number; height: number }>();
  const stage = useRef<HTMLDivElement>(null);
  const no = useRef<HTMLButtonElement>(null);

  const { steps, end, ask } = tasks[task];
  const step = phase === "run" ? steps[at] : undefined;
  const asking = Boolean(step && !allowed && (mode === "help" || (mode === "do" && !step.free)));
  const acting = Boolean(step && mode !== "teach" && !asking);

  const advance = useCallback(() => {
    if (!step) return;
    setMenu(step.target === "view" || step.target === "file" ? step.target : undefined);
    if (step.target === "zoom") setZoom(true);
    setAllowed(false);
    if (at + 1 < steps.length) setAt(at + 1);
    else setPhase("done");
  }, [at, step, steps.length]);

  // Before it acts, AnyGuide shows for about a second what it will do.
  useEffect(() => {
    if (!acting) return;
    const wait = setTimeout(advance, 1200);
    return () => clearTimeout(wait);
  }, [acting, advance]);

  useEffect(() => {
    if (asking) no.current?.focus({ preventScroll: true });
  }, [asking]);

  useEffect(() => {
    if (phase !== "run") return;
    const key = (e: KeyboardEvent) => e.key === "Escape" && setPhase("stopped");
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, [phase]);

  still(() => {
    const el = stage.current;
    if (!el || !step) return setBox(undefined);
    const measure = () => {
      const target = el.querySelector(`[data-target="${step.target}"]`);
      if (!target) return setBox(undefined);
      const [a, b] = [el.getBoundingClientRect(), target.getBoundingClientRect()];
      setBox({ left: b.left - a.left - 4, top: b.top - a.top - 4, width: b.width + 8, height: b.height + 8 });
    };
    measure();
    const size = new ResizeObserver(measure);
    size.observe(el);
    return () => size.disconnect();
  }, [step, menu]);

  const press = (target: Target) => () => {
    if (step?.target === target) return advance();
    if (target === "view" || target === "file") setMenu(menu === target ? undefined : target);
    else {
      setMenu(undefined);
      if (target === "zoom") setZoom(true);
    }
  };
  const start = () => {
    setMenu(undefined);
    setZoom(false);
    setAllowed(false);
    setAt(0);
    setPhase("run");
  };
  const reset = () => {
    setPhase("idle");
    setMenu(undefined);
    setZoom(false);
  };

  return (
    <div className="stage" ref={stage}>
      <div className="win letter" role="group" aria-label="Letter, an example app">
        <div className="win-bar">
          <span>Letter</span>
          <i aria-hidden="true" />
        </div>
        <div className="menus">
          <div>
            <button type="button" data-target="file" aria-expanded={menu === "file"} onClick={press("file")}>
              File
            </button>
            {menu === "file" && (
              <div className="drop">
                <button type="button" onClick={() => setMenu(undefined)}>Open</button>
                <button type="button" onClick={() => setMenu(undefined)}>Save</button>
                <button type="button" data-target="print" onClick={press("print")}>Print</button>
              </div>
            )}
          </div>
          <div>
            <button type="button" data-target="view" aria-expanded={menu === "view"} onClick={press("view")}>
              View
            </button>
            {menu === "view" && (
              <div className="drop">
                <button type="button" data-target="zoom" onClick={press("zoom")}>Zoom in</button>
                <button
                  type="button"
                  onClick={() => {
                    setZoom(false);
                    setMenu(undefined);
                  }}
                >
                  Zoom out
                </button>
              </div>
            )}
          </div>
          <button type="button" className="tool" data-target="pdf" onClick={press("pdf")}>
            Export as PDF
          </button>
        </div>
        <div className={zoom ? "paper big" : "paper"}>
          <p>Dear Ms. Rahman,</p>
          <p>Thank you for your kind letter. I am happy to tell you that the garden club will meet again on Saturday morning, at ten o’clock, in the community hall.</p>
          <p>Please bring your seeds and a cup. There will be tea.</p>
          <p>With warm wishes,<br />Anna</p>
        </div>
      </div>

      <div className="win app" role="group" aria-label="AnyGuide, a small copy">
        <div className="win-bar dark">
          <Logo size={16} />
          <span>AnyGuide</span>
          <i aria-hidden="true" />
        </div>
        {phase === "idle" ? (
          <>
            <div className="asks" role="group" aria-label="What do you want to do?">
              {tasks.map((t, i) => (
                <button type="button" key={t.ask} aria-pressed={i === task} onClick={() => setTask(i)}>
                  {t.ask}
                </button>
              ))}
            </div>
            <div className="modes" role="group" aria-label="How much may it do?">
              {modes.map((m) => (
                <button type="button" key={m.id} aria-pressed={m.id === mode} onClick={() => setMode(m.id)}>
                  <b>{m.name}</b>
                  <span>{m.text}</span>
                </button>
              ))}
            </div>
            <div className="app-foot">
              <span>Pick a task and a mode</span>
              <button type="button" className="white" data-guide="start" onClick={start}>
                Start
              </button>
            </div>
          </>
        ) : (
          <>
            <div className="log">
              <h3>{ask}</h3>
              <ol>
                <li>Looked at the Letter window</li>
                {steps.slice(0, phase === "done" ? steps.length : at).map((s) => (
                  <li key={s.target}>{mode === "teach" ? `You clicked “${s.name}”` : `Clicked “${s.name}”`}</li>
                ))}
              </ol>
            </div>
            <div className="app-foot">
              <span role="status">
                {phase === "done" && end}
                {phase === "stopped" && "Stopped. Nothing else was clicked."}
                {step && (asking ? "Waiting for your answer" : mode === "teach" ? `Click “${step.name}”` : `Clicking “${step.name}”`)}
              </span>
              {phase === "run" ? (
                <button type="button" className="white" onClick={() => setPhase("stopped")}>Stop</button>
              ) : (
                <button type="button" className="white" onClick={reset}>Try another</button>
              )}
            </div>
          </>
        )}
      </div>

      {step && box && (
        <div className="ring" style={box} aria-hidden="true">
          <span>{mode === "teach" ? `Click “${step.name}”` : `AnyGuide will click “${step.name}”`}</span>
        </div>
      )}

      {asking && step && (
        <div className="dialog" role="alertdialog" aria-label="AnyGuide asks" aria-describedby="demo-question">
          <p id="demo-question">Allow AnyGuide to click “{step.name}” in Letter?</p>
          <div>
            <button type="button" onClick={() => setAllowed(true)}>Yes</button>
            <button type="button" ref={no} onClick={() => setPhase("stopped")}>No</button>
          </div>
        </div>
      )}
    </div>
  );
}
