import { useEffect, useRef, useState } from "react";
import { type Screen, screens } from "../content";
import { useCalm } from "../hooks";

const COLS = 7;
const ROWS = 5;
const ROUND = 1500; // how strongly the board bends: smaller is rounder

// Every third place is empty, so that the grid shows between the pictures.
const cells = Array.from({ length: COLS * ROWS }, (_, i) => {
  const [col, row] = [i % COLS, Math.floor(i / COLS)];
  return { col, row, screen: (col + row * 2) % 3 === 2 ? undefined : screens[(col * 2 + row * 3) % screens.length] };
});

const wrap = (value: number, size: number) => ((((value + size / 2) % size) + size) % size) - size / 2;

/** All screens on a curved board that can be dragged around. */
export function Board() {
  const board = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const [shown, setShown] = useState<Screen>(screens[0]);
  const calm = useCalm();

  const open = (screen: Screen) => {
    setShown(screen);
    dialog.current?.showModal();
  };
  const next = (by: number) => setShown(screens[(screens.indexOf(shown) + by + screens.length) % screens.length]);

  useEffect(() => {
    const el = board.current!;
    const tiles = [...el.querySelectorAll<HTMLElement>("[data-tile]")];
    let [x, y, vx, vy] = [0, 0, 0, 0];
    let held: { id: number; x: number; y: number; far: number } | undefined;
    let frame = 0;
    let seen = false;

    const draw = () => {
      const width = tiles[0].offsetWidth;
      const height = tiles[0].offsetHeight;
      if (!held) {
        x += vx;
        y += vy;
        vx *= 0.94;
        vy *= 0.94;
        if (!calm) x -= 0.35;
      }
      tiles.forEach((tile, i) => {
        const { col, row } = cells[i];
        const px = wrap(col * width + x, COLS * width);
        const py = wrap(row * height + y, ROWS * height);
        const deep = -(px * px + py * py) / (2 * ROUND);
        tile.style.transform = `translate3d(${px}px, ${py}px, ${deep}px) rotateY(${px / ROUND}rad) rotateX(${-py / ROUND}rad)`;
      });
      frame = seen && (!calm || held || Math.abs(vx) + Math.abs(vy) > 0.05) ? requestAnimationFrame(draw) : 0;
    };
    const wake = () => {
      frame ||= requestAnimationFrame(draw);
    };
    const down = (e: PointerEvent) => {
      if (e.button) return;
      held = { id: e.pointerId, x: e.clientX, y: e.clientY, far: 0 };
      vx = vy = 0;
      wake();
    };
    const move = (e: PointerEvent) => {
      if (held?.id !== e.pointerId) return;
      const [dx, dy] = [e.clientX - held.x, e.clientY - held.y];
      held = { ...held, x: e.clientX, y: e.clientY, far: held.far + Math.abs(dx) + Math.abs(dy) };
      // Only once it is really a drag, as a captured pointer cannot click a picture.
      if (held.far > 6 && !el.hasPointerCapture(e.pointerId)) el.setPointerCapture(e.pointerId);
      vx = dx;
      vy = e.pointerType === "mouse" ? dy : 0;
      x += vx;
      y += vy;
      wake();
    };
    const up = () => {
      held = undefined;
      wake();
    };
    const watch = new IntersectionObserver(([one]) => {
      seen = one.isIntersecting;
      if (seen) wake();
    });
    const size = new ResizeObserver(wake);
    watch.observe(el);
    size.observe(el);
    draw();
    el.addEventListener("pointerdown", down);
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
    return () => {
      cancelAnimationFrame(frame);
      watch.disconnect();
      size.disconnect();
      el.removeEventListener("pointerdown", down);
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
    };
  }, [calm]);

  return (
    <>
      {/* The same pictures are in the list below, which works with a keyboard. */}
      <div className="board" ref={board} aria-hidden="true">
        <div className="plane">
          {cells.map(({ screen }, i) => (
            <div data-tile key={i}>
              {screen && (
                <div className="tile" style={{ background: screen.ground }} onClick={() => open(screen)}>
                  <img src={`/shots/${screen.file}.webp`} alt="" width={screen.width} height={screen.height} loading="lazy" draggable={false} />
                </div>
              )}
            </div>
          ))}
        </div>
      </div>
      <div className="screen-list">
        <p>Drag the board, or pick a screen:</p>
        {screens.map((s) => (
          <button type="button" key={s.file} onClick={() => open(s)}>
            {s.name}
          </button>
        ))}
      </div>
      <dialog
        ref={dialog}
        className="viewer"
        aria-label={shown.name}
        onClick={(e) => e.target === e.currentTarget && dialog.current?.close()}
        onKeyDown={(e) => {
          if (e.key === "ArrowRight") next(1);
          if (e.key === "ArrowLeft") next(-1);
        }}
      >
        <div>
          <img src={`/shots/${shown.file}.webp`} alt={`AnyGuide: ${shown.text}`} width={shown.width} height={shown.height} loading="lazy" />
          <aside>
            <h3>{shown.name}</h3>
            <p>{shown.text}</p>
            <div>
              <button type="button" onClick={() => next(-1)}>Previous</button>
              <button type="button" onClick={() => next(1)}>Next</button>
              <button type="button" onClick={() => dialog.current?.close()}>Close</button>
            </div>
          </aside>
        </div>
      </dialog>
    </>
  );
}
