import { useEffect, useState } from "react";

interface Spot {
  left: number;
  top: number;
  width: number;
  height: number;
  text: string;
}

function look(): Spot[] {
  const spots: Spot[] = [];
  for (const el of document.querySelectorAll<HTMLElement>("a, button, summary, [role=switch]")) {
    const box = el.getBoundingClientRect();
    if (box.width < 4 || box.height < 4 || box.bottom < 0 || box.top > innerHeight || box.right < 0 || box.left > innerWidth) continue;
    if (el.closest("[aria-hidden=true]")) continue;
    const role = el.getAttribute("role") === "switch" ? "Switch" : el.tagName === "A" ? "Link" : "Button";
    const name = (el.getAttribute("aria-label") ?? el.innerText).replace(/\s+/g, " ").trim().slice(0, 28);
    spots.push({ left: box.left, top: box.top, width: box.width, height: box.height, text: `${role} “${name}”` });
  }
  return spots;
}

/** Outlines every control on the screen with its kind and name, which is what AnyGuide reads from a window. */
export function Sight() {
  const [spots, setSpots] = useState<Spot[]>([]);
  useEffect(() => {
    let frame = 0;
    const ask = () => {
      frame ||= requestAnimationFrame(() => {
        frame = 0;
        setSpots(look());
      });
    };
    ask();
    const often = setInterval(ask, 400);
    addEventListener("scroll", ask, { passive: true });
    addEventListener("resize", ask);
    return () => {
      clearInterval(often);
      cancelAnimationFrame(frame);
      removeEventListener("scroll", ask);
      removeEventListener("resize", ask);
    };
  }, []);
  return (
    <div className="sight" aria-hidden="true">
      {spots.map((s, i) => (
        <i key={i} style={{ transform: `translate(${s.left}px, ${s.top}px)`, width: s.width, height: s.height }}>
          <span>{s.text}</span>
        </i>
      ))}
      <p>AnyGuide sees {spots.length} controls here</p>
    </div>
  );
}
