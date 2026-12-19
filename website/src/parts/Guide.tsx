import { useEffect, useRef, useState } from "react";
import { useCalm } from "../hooks";
import { Logo } from "./Logo";

const goals = [
  { want: "Get AnyGuide", target: "get", say: "Click here to get it" },
  { want: "See it work", target: "start", say: "Click “Start”" },
  { want: "Use a free AI", target: "kind-pc", say: "These run on your own PC" },
  { want: "Connect my AI agent", target: "copy-setup", say: "Copy this into your agent’s settings" },
  { want: "Check the source code", target: "repo", say: "Everything is here" },
];

/** AnyGuide on its own website: pick what you want, and the ring shows where to click. */
export function Guide() {
  const [open, setOpen] = useState(false);
  const [goal, setGoal] = useState<(typeof goals)[number]>();
  const ring = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const [small, setSmall] = useState(false);
  const calm = useCalm();

  // On a phone, only the picture stays once the person reads on.
  useEffect(() => {
    const scrolled = () => setSmall(scrollY > 300);
    scrolled();
    addEventListener("scroll", scrolled, { passive: true });
    return () => removeEventListener("scroll", scrolled);
  }, []);

  useEffect(() => {
    if (!goal) return;
    const target = document.querySelector<HTMLElement>(`[data-guide="${goal.target}"]`);
    if (!target) return setGoal(undefined);
    target.scrollIntoView({ block: "center", behavior: calm ? "instant" : "smooth" });
    target.focus({ preventScroll: true });
    let frame = 0;
    const follow = () => {
      const box = target.getBoundingClientRect();
      const el = ring.current;
      if (el) {
        el.style.transform = `translate(${box.left - 7}px, ${box.top - 7}px)`;
        el.style.width = `${box.width + 14}px`;
        el.style.height = `${box.height + 14}px`;
        el.classList.toggle("to-left", box.left > innerWidth - 260);
        el.classList.toggle("above", box.bottom > innerHeight - 140);
      }
      frame = requestAnimationFrame(follow);
    };
    follow();
    const done = () => setGoal(undefined);
    target.addEventListener("click", done);
    return () => {
      cancelAnimationFrame(frame);
      target.removeEventListener("click", done);
    };
  }, [goal, calm]);

  useEffect(() => {
    if (!open && !goal) return;
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      setGoal(undefined);
      setOpen(false);
      button.current?.focus({ preventScroll: true });
    };
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, [open, goal]);

  return (
    <>
      <div className="guide">
        {open && (
          <div className="guide-menu" id="guide-menu">
            <p>What do you want to do?</p>
            {goals.map((g) => (
              <button
                type="button"
                key={g.want}
                onClick={() => {
                  setOpen(false);
                  setGoal(g);
                }}
              >
                {g.want}
              </button>
            ))}
          </div>
        )}
        {goal ? (
          <button type="button" className="guide-button" ref={button} onClick={() => setGoal(undefined)}>
            <Logo size={24} />
            <span role="status">{goal.say}</span>
            <b>Stop</b>
          </button>
        ) : (
          <button
            type="button"
            className={small && !open ? "guide-button small" : "guide-button"}
            ref={button}
            aria-expanded={open}
            aria-controls="guide-menu"
            onClick={() => setOpen(!open)}
          >
            <Logo size={24} />
            <span>Show me how</span>
          </button>
        )}
      </div>
      {goal && (
        <div className="page-ring" ref={ring} aria-hidden="true">
          <span>{goal.say}</span>
        </div>
      )}
    </>
  );
}
