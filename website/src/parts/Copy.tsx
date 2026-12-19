import { useEffect, useState } from "react";

export function Copy({ text, label, guide }: { text: string; label: string; guide?: string }) {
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
