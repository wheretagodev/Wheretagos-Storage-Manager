import { api, type Cloud } from "./api";
import { prefs, t } from "./prefs.svelte";

export const CLOUD_LABEL: Record<Cloud["provider"], string> = { onedrive: "OneDrive", google: "Google Drive" };

/** The user's favourite cloud first. */
export const byDefault = (clouds: Cloud[]) => [...clouds].sort((a, b) => Number(b.provider === prefs.cloud) - Number(a.provider === prefs.cloud));

/** Asks, then sends files to a cloud folder. Returns what happened, or null when the user said no. */
export async function sendToCloud(paths: string[], cloud: Cloud): Promise<string | null> {
  const name = paths.length === 1 ? paths[0].slice(paths[0].lastIndexOf("\\") + 1) : t("{n} items", { n: paths.length });
  const ask = t("Move {name} to {cloud}? It is uploaded first; the space on this PC is freed only once it is in the cloud.", { name, cloud: CLOUD_LABEL[cloud.provider] });
  if (!confirm(ask)) return null;
  const errors: string[] = [];
  for (const p of paths) await api.cloudUpload(p, cloud.root).catch((e) => errors.push(String(e)));
  if (errors.length) return t("{n} could not be sent: {why}", { n: errors.length, why: errors[0] });
  return t("On its way. Follow it in the Cloud section.");
}
