import { Button } from "@/components/ui";
import type { useUpdate } from "@/lib/update";

/** Bottom of the sidebar: quiet version line, or a small panel when a new version is out. */
export function UpdateBox({ u, inRoom }: { u: ReturnType<typeof useUpdate>; inRoom: boolean }) {
  if (!u.version) return null;
  if (u.phase === "available" || u.phase === "installing") {
    return (
      <div className="flex w-full flex-col gap-2 rounded-lg border border-line bg-card p-3">
        <p className="text-[13px]">Version {u.next} is ready</p>
        <Button look="primary" className="w-full" disabled={inRoom || u.phase === "installing"} onClick={u.install}
          title={inRoom ? "Leave the room first" : undefined}>
          {u.phase === "installing" ? `Updating ${u.progress}%` : "Update and restart"}
        </Button>
        {inRoom && <p className="text-[13px] text-ink-3">Leave the room to update</p>}
      </div>
    );
  }
  const note = { idle: "", checking: "Checking…", current: "Up to date", failed: "Couldn't check" }[u.phase];
  return (
    <button type="button" onClick={u.check} disabled={u.phase === "checking"}
      className="w-full rounded-lg px-2 py-1 text-left font-mono text-xs text-ink-3 transition-colors duration-150 hover:bg-raised hover:text-ink-2"
      title="Check for updates">
      v{u.version}{note && ` · ${note}`}
    </button>
  );
}
