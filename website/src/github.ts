import { useEffect, useState } from "react";

export const REPO = "https://github.com/TheLunatic1/anyguide-desktop";
export const VERSION = __VERSION__;
const API = "https://api.github.com/repos/TheLunatic1/anyguide-desktop";
const KEPT = "anyguide-github";
/** All tabs share one answer for this long, because of GitHub's hourly limit. */
const KEEP_FOR = 30 * 60 * 1000;
/** If GitHub does not answer, an older answer still helps for this long. */
const USE_FOR = 24 * 60 * 60 * 1000;

export interface File {
  url: string;
  /** Not known if GitHub did not answer. */
  megabytes?: string;
}

export interface Release {
  version: string;
  date: string;
  url: string;
  early: boolean;
  setup?: File;
  portable?: File;
}

export interface GitHub {
  /** "none" means that GitHub answered and nothing has been released. */
  state: "loading" | "found" | "none" | "failed";
  releases: Release[];
  stars?: number;
  changed?: string;
}

// biome-ignore lint: the shape is GitHub's, and every use below checks it.
type Json = any;

const day = (text: string) =>
  new Date(text).toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" });

function file(release: Json, ending: string): File | undefined {
  const asset = (release.assets ?? []).find((a: Json) => String(a.name).endsWith(ending));
  if (!asset || !String(asset.browser_download_url).startsWith(`${REPO}/releases/download/`)) return;
  return { url: asset.browser_download_url, megabytes: (asset.size / 1e6).toFixed(0) };
}

async function ask(): Promise<GitHub> {
  const get = async (path: string): Promise<Json> => {
    const answer = await fetch(API + path, { headers: { accept: "application/vnd.github+json" } });
    if (!answer.ok) throw new Error(`GitHub said ${answer.status}`);
    return answer.json();
  };
  const [list, repo] = await Promise.all([get("/releases?per_page=10"), get("").catch(() => null)]);
  const releases: Release[] = list
    .filter((r: Json) => !r.draft)
    .map((r: Json) => ({
      version: String(r.tag_name).replace(/^v/, ""),
      date: day(r.published_at),
      url: `${REPO}/releases/tag/${encodeURIComponent(r.tag_name)}`,
      early: Boolean(r.prerelease),
      setup: file(r, "-setup.msi"),
      portable: file(r, "-portable.exe"),
    }));
  // The newest finished version goes first; a test version only if there is nothing else.
  const newest = releases.findIndex((r) => !r.early);
  if (newest > 0) releases.unshift(...releases.splice(newest, 1));
  return {
    state: releases.length ? "found" : "none",
    releases,
    stars: repo?.stargazers_count,
    changed: repo?.pushed_at && day(repo.pushed_at),
  };
}

const direct = (ending: string): File => ({
  url: `${REPO}/releases/download/v${VERSION}/AnyGuide-${VERSION}${ending}`,
});

/**
 * The files of the version this site was built with. GitHub answers only 60
 * questions an hour from one address, which many people can share, but its
 * downloads have no such limit.
 */
export const BUILT: Release = {
  version: VERSION,
  date: "",
  url: `${REPO}/releases/tag/v${VERSION}`,
  early: false,
  setup: direct("-setup.msi"),
  portable: direct("-portable.exe"),
};

let asked: Promise<GitHub> | undefined;

function once(): Promise<GitHub> {
  asked ??= (async () => {
    let kept: { at: number; site: string; data: GitHub } | null = null;
    try {
      kept = JSON.parse(localStorage.getItem(KEPT) ?? "null");
    } catch {
      // Nothing kept, or the browser does not allow it.
    }
    // An answer from before this version of the site may miss its release.
    const age = kept?.site === VERSION ? Date.now() - kept.at : Infinity;
    if (kept && age < KEEP_FOR) return kept.data;
    let data: GitHub;
    try {
      data = await ask();
    } catch (error) {
      if (kept && age < USE_FOR) return kept.data;
      throw error;
    }
    try {
      localStorage.setItem(KEPT, JSON.stringify({ at: Date.now(), site: VERSION, data }));
    } catch {
      // Not keeping it only means asking again.
    }
    return data;
  })();
  return asked;
}

/** The newest versions and a few facts, straight from GitHub. */
export function useGitHub(): GitHub {
  const [data, setData] = useState<GitHub>({ state: "loading", releases: [] });
  useEffect(() => {
    let here = true;
    once().then(
      (d) => here && setData(d),
      () => here && setData({ state: "failed", releases: [] }),
    );
    return () => {
      here = false;
    };
  }, []);
  return data;
}
