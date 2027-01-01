import { useShallow } from "zustand/react/shallow";
import { appCopy, useAppLocale } from "@/app/copy";
import { useButlerStore } from "@/app/store";
import { CircleAlert, NavRailItem, ProgressRing } from "@/butler-ds";
import { updatePercent, useUpdateProgressStore } from "@/stores/updateProgressStore";

/** An app update in progress; pressing it opens the update settings, which restart the app. */
export function RailUpdateItem() {
  useAppLocale();
  const { stage, percent } = useUpdateProgressStore(useShallow(({ progress }) => ({
    stage: progress?.error_code === "update_cancelled" ? "idle" : progress?.stage ?? "idle", percent: updatePercent(progress),
  })));
  if (["idle", "completed"].includes(stage)) return null;
  const copy = appCopy.shell.update;
  const label = stage === "downloading" ? copy.downloading : stage === "ready" ? copy.ready : stage === "failed" ? copy.failed : copy.working;
  const icon = stage === "failed" ? <CircleAlert /> : stage === "ready" ? <ProgressRing size="lg" value={1} tone="success" aria-hidden />
    : <ProgressRing size="lg" aria-hidden value={(percent ?? 0) / 100} indeterminate={percent === null} />;
  return <NavRailItem label={percent === null ? label : `${label} ${percent}%`} icon={icon} dataTestClass="sidebar-update-row"
    notice={stage === "ready" ? copy.ready : undefined} onClick={() => useButlerStore.getState().openSettings("updates")} />;
}
