import { useCallback, useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

type Phase = "idle" | "checking" | "current" | "available" | "installing" | "failed";
const inTauri = "__TAURI_INTERNALS__" in window;

/** Checks GitHub Releases once at start; installs only when asked. */
export function useUpdate() {
  const [phase, setPhase] = useState<Phase>("idle");
  const [version, setVersion] = useState("");
  const [update, setUpdate] = useState<Update | null>(null);
  const [progress, setProgress] = useState(0);

  const run = useCallback(async () => {
    if (!inTauri) return;
    setPhase("checking");
    try {
      const u = await check();
      setUpdate(u);
      setPhase(u ? "available" : "current");
    } catch {
      setPhase("failed");
    }
  }, []);

  useEffect(() => {
    if (!inTauri) return;
    getVersion().then(setVersion).catch(() => {});
    void run();
  }, [run]);

  const install = async () => {
    if (!update) return;
    setPhase("installing");
    let total = 0, got = 0;
    try {
      await update.downloadAndInstall((e) => {
        if (e.event === "Started") total = e.data.contentLength ?? 0;
        if (e.event === "Progress") { got += e.data.chunkLength; if (total) setProgress(Math.round((got / total) * 100)); }
      });
      await relaunch();
    } catch {
      setPhase("failed");
    }
  };

  return { phase, version, next: update?.version, progress, check: run, install };
}
