import { type RefObject, useEffect, useState, useSyncExternalStore } from "react";

const CALM = "(prefers-reduced-motion: reduce)";

/** True if the person asked their system for less motion. */
export function useCalm() {
  return useSyncExternalStore(
    (changed) => {
      const query = matchMedia(CALM);
      query.addEventListener("change", changed);
      return () => query.removeEventListener("change", changed);
    },
    () => matchMedia(CALM).matches,
    () => false,
  );
}

/** Sets --p on an element: 0 when its top enters the screen, 1 when its end nears the middle. */
export function useProgress(ref: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    let frame = 0;
    const measure = () => {
      frame = 0;
      const box = el.getBoundingClientRect();
      const start = innerHeight * 0.85;
      const way = box.height + innerHeight * 0.35;
      el.style.setProperty("--p", String(Math.min(1, Math.max(0, (start - box.top) / way))));
    };
    const ask = () => {
      frame ||= requestAnimationFrame(measure);
    };
    measure();
    addEventListener("scroll", ask, { passive: true });
    addEventListener("resize", ask);
    return () => {
      cancelAnimationFrame(frame);
      removeEventListener("scroll", ask);
      removeEventListener("resize", ask);
    };
  }, [ref]);
}

/** Which of these elements is at the middle of the screen. */
export function useCurrent(selector: string) {
  const [current, setCurrent] = useState(0);
  useEffect(() => {
    const all = [...document.querySelectorAll(selector)];
    const watch = new IntersectionObserver(
      (seen) => {
        for (const one of seen) if (one.isIntersecting) setCurrent(all.indexOf(one.target));
      },
      { rootMargin: "-49% 0px -49% 0px" },
    );
    for (const el of all) watch.observe(el);
    return () => watch.disconnect();
  }, [selector]);
  return current;
}
