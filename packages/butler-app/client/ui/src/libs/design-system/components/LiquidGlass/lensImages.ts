import { bendTile, LENS_RADIUS, rimPixels } from "./lens";

/** Name, column and row of each tile: the corners, then the edges between them. */
export const TILES = [
  ["tl", 0, 0], ["tr", 2, 0], ["bl", 0, 2], ["br", 2, 2], ["t", 1, 0], ["b", 1, 2], ["l", 0, 1], ["r", 2, 1],
] as const;

export interface LensImages { tiles: string[]; rim: string; rimSlice: number }

/** A 32-bit bitmap: exact values, unlike a canvas, which premultiplies them. */
function bitmapUrl({ pixels, w, h }: { pixels: Uint8ClampedArray; w: number; h: number }): string {
  const bytes = new Uint8Array(122 + pixels.length);
  const view = new DataView(bytes.buffer);
  bytes.set([0x42, 0x4d]);
  const put = (offset: number, value: number) => view.setUint32(offset, value, true);
  put(2, bytes.length); put(10, 122); put(14, 108);
  view.setInt32(18, w, true); view.setInt32(22, -h, true);
  view.setUint16(26, 1, true); view.setUint16(28, 32, true);
  put(30, 3); put(34, pixels.length);
  put(54, 0xff); put(58, 0xff00); put(62, 0xff0000); put(66, 0xff000000);
  put(70, 0x73524742); // sRGB
  bytes.set(pixels, 122);
  let text = "";
  for (let i = 0; i < bytes.length; i += 8192) text += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return `data:image/bmp;base64,${btoa(text)}`;
}

const cache = new Map<number, Promise<LensImages>>();

/** The lens's images, decoded. One set serves every surface size and corner radius. */
export function lensImages(dpr: number): Promise<LensImages> {
  const known = cache.get(dpr);
  if (known) return known;
  const radius = LENS_RADIUS;
  const start = [0, radius, radius + 2];
  const span = [radius, 2, radius];
  const tiles = TILES.map(([, column, row]) => bitmapUrl(bendTile(radius, dpr, start[column]!, start[row]!, span[column]!, span[row]!)));
  const rim = bitmapUrl(rimPixels(radius, dpr));
  const images = Promise.all([...tiles, rim].map((source) => {
    const image = new Image();
    image.src = source;
    return image.decode();
  })).then(() => ({ tiles, rim, rimSlice: Math.round(radius * dpr) }));
  cache.set(dpr, images);
  return images;
}
