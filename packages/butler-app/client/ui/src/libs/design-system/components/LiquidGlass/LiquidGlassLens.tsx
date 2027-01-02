import { useId, useLayoutEffect, useRef, type RefObject } from "react";
import { LENS, lensScale } from "./lens";
import { lensImages, TILES, type LensImages } from "./lensImages";
import styles from "./LiquidGlass.module.css";

/** Only Chromium bends a backdrop with an SVG filter; elsewhere the surface keeps its own glass. */
const bendsBackdrops = () => typeof navigator !== "undefined" && /Chrom(e|ium)\//u.test(navigator.userAgent);

function placeTiles(filter: SVGFilterElement, width: number, height: number, radius: number, dpr: number) {
  // Tiles start on device pixels, so no seam is ever blended.
  const snap = (value: number) => Math.ceil(value * dpr - 0.01) / dpr;
  const right = snap(width - radius);
  const bottom = snap(height - radius);
  const x = [0, radius, right], w = [radius, right - radius, radius];
  const y = [0, radius, bottom], h = [radius, bottom - radius, radius];
  const place = (element: Element, column: number, row: number) => {
    for (const [name, value] of [["x", x[column]], ["y", y[row]], ["width", w[column]], ["height", h[row]]] as const) {
      element.setAttribute(name, String(Math.max(0, value!)));
    }
  };
  filter.querySelectorAll("feImage").forEach((image, index) => place(image, TILES[index]![1], TILES[index]![2]));
  place(filter.querySelector("feFlood")!, 1, 1);
  filter.querySelector("feDisplacementMap")!.setAttribute("scale", String(lensScale(radius)));
}

function showImages(surface: HTMLElement, filter: SVGFilterElement, images: LensImages) {
  filter.querySelectorAll("feImage").forEach((image, index) => image.setAttribute("href", images.tiles[index]!));
  surface.style.setProperty("--liquid-glass-rim", `url("${images.rim}") ${images.rimSlice}`);
}

/** Keeps the lens fitted to `surface`. A resize only moves and scales the tiles; only a new display density needs new images. */
function fitLens(surface: HTMLElement, filter: SVGFilterElement): () => void {
  let shown = 0;
  let live = true;
  const fit = () => {
    const width = surface.offsetWidth, height = surface.offsetHeight;
    const dpr = window.devicePixelRatio || 1;
    const corner = Number.parseFloat(getComputedStyle(surface).borderTopLeftRadius);
    const radius = Math.floor(Math.min(corner, width / 2, height / 2) * dpr) / dpr;
    if (!(radius > 0)) return;
    placeTiles(filter, width, height, radius, dpr);
    surface.style.setProperty("--liquid-glass-corner", `${radius}px`);
    if (dpr === shown) return;
    shown = dpr;
    void lensImages(dpr).then((images) => {
      if (!live || shown !== dpr) return;
      showImages(surface, filter, images);
      surface.style.setProperty("--liquid-glass-lens", `url("#${filter.id}")`);
      surface.dataset.liquidGlass = "";
    });
  };
  const observer = new ResizeObserver(fit);
  observer.observe(surface, { box: "border-box" });
  fit();
  return () => {
    live = false;
    observer.disconnect();
    delete surface.dataset.liquidGlass;
  };
}

/** Turns `surface` (with `liquidGlassSurfaceClassName`) into Liquid Glass; render it beside the surface. */
export function LiquidGlassLens({ surface }: { surface: RefObject<HTMLElement | null> }) {
  const id = `liquid-glass-${useId().replaceAll(/[^\w-]/gu, "")}`;
  const filter = useRef<SVGFilterElement>(null);
  useLayoutEffect(() => {
    if (surface.current && filter.current && bendsBackdrops()) return fitLens(surface.current, filter.current);
  }, [surface]);
  return (
    <svg aria-hidden="true" className={styles.lens} width="0" height="0">
      <filter ref={filter} id={id} x="0" y="0" width="8000" height="8000" filterUnits="userSpaceOnUse"
        primitiveUnits="userSpaceOnUse" colorInterpolationFilters="sRGB">
        <feGaussianBlur in="SourceGraphic" stdDeviation={LENS.frost} edgeMode="duplicate" result="frost" />
        <feFlood floodColor="rgb(128 128 128)" floodOpacity={128 / 255} result="middle" />
        {TILES.map(([name]) => <feImage key={name} preserveAspectRatio="none" result={name} />)}
        <feMerge result="map">
          <feMergeNode in="middle" />
          {TILES.map(([name]) => <feMergeNode key={name} in={name} />)}
        </feMerge>
        <feDisplacementMap in="frost" in2="map" xChannelSelector="R" yChannelSelector="A" />
      </filter>
    </svg>
  );
}
