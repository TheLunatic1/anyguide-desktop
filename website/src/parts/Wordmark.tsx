import { useEffect, useRef } from "react";
import { useCalm } from "../hooks";

const LETTERS = [..."AnyGuide"];
const NARROW = 62;
const WIDE = 150;

/** The name across the whole page. Letters widen near the pointer, and the ring goes to the nearest one. */
export function Wordmark() {
  const line = useRef<HTMLDivElement>(null);
  const calm = useCalm();

  useEffect(() => {
    const el = line.current!;
    const letters = [...el.querySelectorAll<HTMLElement>("[data-letter]")];
    const ring = el.querySelector<HTMLElement>(".glow")!;
    const widths = letters.map(() => NARROW);
    let at = 3; // the letter that is wide, as a position in the word
    let goal = 3;
    let touched = 0;
    let frame = 0;
    let shown = false;

    const draw = () => {
      let moving = Math.abs(goal - at) > 0.002;
      at += (goal - at) * 0.12;
      letters.forEach((letter, i) => {
        const near = Math.exp(-((i - at) ** 2) / 0.75);
        const want = NARROW + (WIDE - NARROW) * near;
        if (Math.abs(want - widths[i]) > 0.1) {
          widths[i] = want;
          letter.style.fontStretch = `${want.toFixed(1)}%`;
          moving = true;
        }
      });
      const low = Math.max(0, Math.min(letters.length - 1, Math.floor(at)));
      const high = Math.min(letters.length - 1, low + 1);
      const part = at - low;
      const [a, b] = [letters[low], letters[high]];
      const left = a.offsetLeft + (b.offsetLeft - a.offsetLeft) * part;
      const width = a.offsetWidth + (b.offsetWidth - a.offsetWidth) * part;
      ring.style.transform = `translateX(${left}px)`;
      ring.style.width = `${width}px`;
      frame = moving && shown ? requestAnimationFrame(draw) : 0;
    };
    const wake = () => {
      frame ||= requestAnimationFrame(draw);
    };
    const point = (e: PointerEvent) => {
      if (calm) return;
      touched = Date.now();
      const box = el.getBoundingClientRect();
      goal = Math.max(0, Math.min(letters.length - 1, ((e.clientX - box.left) / box.width) * letters.length - 0.5));
      wake();
    };
    // With nobody pointing, the ring moves on by itself now and then.
    const wander = setInterval(() => {
      if (calm || !shown || document.hidden || Date.now() - touched < 4000) return;
      goal = (Math.round(goal) + 3) % letters.length;
      wake();
    }, 2600);
    const watch = new IntersectionObserver(([seen]) => {
      shown = seen.isIntersecting;
      if (shown) wake();
    });
    const size = new ResizeObserver(wake);
    watch.observe(el);
    size.observe(el);
    document.fonts.ready.then(wake);
    el.addEventListener("pointermove", point);
    el.addEventListener("pointerdown", point);
    return () => {
      clearInterval(wander);
      cancelAnimationFrame(frame);
      watch.disconnect();
      size.disconnect();
      el.removeEventListener("pointermove", point);
      el.removeEventListener("pointerdown", point);
    };
  }, [calm]);

  return (
    <div className="wordmark" ref={line} aria-hidden="true">
      {LETTERS.map((letter, i) => (
        <span data-letter key={i}>
          {letter}
        </span>
      ))}
      <i className="glow" />
    </div>
  );
}
