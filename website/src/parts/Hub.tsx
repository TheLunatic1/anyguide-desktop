import { useEffect, useRef, useState } from "react";
import { type Kind, kinds, services } from "../content";
import { Logo } from "./Logo";

const half = Math.ceil(services.length / 2);
const sides = [services.filter((_, i) => i % 2 === 0), services.filter((_, i) => i % 2 === 1)];

/** Every AI service, joined to AnyGuide in the middle. */
export function Hub() {
  const [kind, setKind] = useState<Kind>("pc");
  const [lines, setLines] = useState<{ d: string; kind: Kind }[]>([]);
  const hub = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const el = hub.current!;
    const measure = () => {
      const a = el.getBoundingClientRect();
      const core = el.querySelector(".core")!.getBoundingClientRect();
      const [cx, cy] = [core.left + core.width / 2 - a.left, core.top + core.height / 2 - a.top];
      setLines(
        [...el.querySelectorAll<HTMLElement>("[data-kind]")].map((pill) => {
          const b = pill.getBoundingClientRect();
          const left = b.left + b.width / 2 - a.left < cx;
          const x = (left ? b.right : b.left) - a.left;
          const y = b.top + b.height / 2 - a.top;
          const bend = (cx - x) * 0.55;
          return { d: `M${x} ${y}C${x + bend} ${y} ${cx - bend * 0.7} ${cy} ${cx} ${cy}`, kind: pill.dataset.kind as Kind };
        }),
      );
    };
    const size = new ResizeObserver(measure);
    size.observe(el);
    document.fonts.ready.then(measure);
    return () => size.disconnect();
  }, []);

  return (
    <>
      <div className="kinds" role="group" aria-label="Kinds of AI">
        {(Object.keys(kinds) as Kind[]).map((id) => (
          <button type="button" key={id} aria-pressed={id === kind} data-guide={`kind-${id}`} onClick={() => setKind(id)}>
            {kinds[id].name}
          </button>
        ))}
      </div>
      <p className="kind-text" aria-live="polite">{kinds[kind].text}</p>
      <div className="hub" ref={hub} style={{ "--rows": half } as React.CSSProperties}>
        <svg aria-hidden="true">
          {[...lines].sort((a, b) => Number(a.kind === kind) - Number(b.kind === kind)).map((line) => (
            <path key={line.d} d={line.d} className={line.kind === kind ? "on" : ""} />
          ))}
        </svg>
        <ul>
          {sides[0].map((s) => (
            <li key={s.name} data-kind={s.kind} className={s.kind === kind ? "on" : ""}>{s.name}</li>
          ))}
        </ul>
        <div className="core"><Logo size={132} /></div>
        <ul>
          {sides[1].map((s) => (
            <li key={s.name} data-kind={s.kind} className={s.kind === kind ? "on" : ""}>{s.name}</li>
          ))}
        </ul>
      </div>
    </>
  );
}
