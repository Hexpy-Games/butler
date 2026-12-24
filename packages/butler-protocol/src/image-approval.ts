/** The reviewed image call on an approval card, shared by desktop and mobile. */
export interface ImageApprovalOperation {
  model: string; prompt: string; images: string[]; mask?: string | null;
  /** Absent when the request names no size and the model applies its own. */
  size?: string | null;
  /** Absent when the model has no quality. */
  quality?: string | null;
}

export interface ImageApprovalCopy {
  model: string; size: string; qualityLabel: string; prompt: string; default: string; auto: string; quality: Record<string, string>;
}

const optionalText = (value: unknown): value is string | null | undefined => value === undefined || value === null || typeof value === "string";

/** Undefined when any fact is unreadable, so part of a call never passes for the whole. */
export function readImageApproval(value: unknown): ImageApprovalOperation | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
  const { model, prompt, images, size, quality, mask } = value as Record<string, unknown>;
  if (typeof model !== "string" || typeof prompt !== "string"
    || !Array.isArray(images) || !images.every((id): id is string => typeof id === "string")
    || !optionalText(size) || !optionalText(quality) || !optionalText(mask)) return undefined;
  return { model, prompt, images, size, quality, mask };
}

/** One line per fact; only the line of a value that does not exist is left out. */
export function imageApprovalLines(image: ImageApprovalOperation, copy: ImageApprovalCopy): string[] {
  const { size, quality } = image;
  return [
    `${copy.model}: ${image.model}`,
    `${copy.size}: ${size === "auto" ? copy.auto : size ?? copy.default}`,
    ...(typeof quality === "string" ? [`${copy.qualityLabel}: ${quality === "auto" ? copy.auto : copy.quality[quality] ?? quality}`] : []),
    `${copy.prompt}: ${image.prompt}`,
  ];
}
