// Round 17: the web pages inside the browser simulation. Invented shops and products,
// drawn here (no network, no real brand). Each page is one SVG on a 540 x 300 sheet that fills the page area from
// its top left corner, so a rect on the sheet times the page scale is a rect in the overlay.
import { BROWSER } from "./copy";
import { L } from "../lang";

export const SHEET = { width: 540, height: 300 } as const;
/** Where things are on the sheets: the photo the visitor picks, the result 버틀러 opens, the price it reads. */
export const SPOT = {
  photo: { x: 24, y: 52, width: 208, height: 208 },
  result: (index: number) => ({ x: 24 + index * 126, y: 96, width: 116, height: 178 }),
  price: { x: 248, y: 125, width: 150, height: 50 },
} as const;

const FONT = "Pretendard Variable, Pretendard, Apple SD Gothic Neo, sans-serif";
type Glow = "amber" | "cream" | "rose" | "wood";
/** Per glass colour: the lit glass, its body colour, its darkest edge, the wall and the table it stands on. */
const SHADE: Record<Glow, { light: string; body: string; deep: string; wall: string; table: string }> = {
  amber: { light: "#fff0cf", body: "#f3a744", deep: "#b8641f", wall: "#e9e1d6", table: "#cfc2b1" },
  cream: { light: "#fffbee", body: "#f1d899", deep: "#b99a55", wall: "#e6e7e1", table: "#c9cbc2" },
  rose: { light: "#fff0ea", body: "#ee9d8d", deep: "#b0584b", wall: "#ece2df", table: "#d2c3be" },
  wood: { light: "#fff3d6", body: "#e0a55e", deep: "#a26a2c", wall: "#e7e0d4", table: "#cbbfad" },
};

/**
 * A lit mushroom lamp, drawn as a shop photograph would show it: on a table against a wall, the glass glowing from
 * inside, its light on the wall and in a pool on the table, a soft contact shadow, a little lens grain. Invented
 * product; one drawing, four glass colours. Drawn inside the given box.
 */
function lamp(x: number, y: number, size: number, glow: Glow, id: string) {
  const { light, body, deep, wall, table } = SHADE[glow];
  const u = size / 100, cx = x + size / 2, at = (v: number) => (y + v * u).toFixed(2), n = (v: number) => (v * u).toFixed(2);
  const wood = glow === "wood";
  const stem = wood ? ["#6f4a22", "#c99a5f", "#a97a42", "#5d3d1b"] : ["#a9a297", "#fdfbf6", "#ddd6ca", "#8d867b"];
  const foot = wood ? ["#d2a56a", "#8a5d2c"] : ["#f1ede6", "#9c958a"];
  return `<g clip-path='url(#${id}c)'><defs>`
    + `<clipPath id='${id}c'><rect x='${x}' y='${y}' width='${size}' height='${size}' rx='${Math.max(4, 5 * u).toFixed(2)}'/></clipPath>`
    + `<linearGradient id='${id}w' x1='0' y1='0' x2='0' y2='1'><stop offset='0' stop-color='${wall}'/><stop offset='1' stop-color='${table}'/></linearGradient>`
    + `<linearGradient id='${id}t' x1='0' y1='0' x2='0' y2='1'><stop offset='0' stop-color='${table}'/><stop offset='1' stop-color='${deep}' stop-opacity='0.35'/></linearGradient>`
    + `<radialGradient id='${id}g' cx='50%' cy='50%' r='50%'><stop offset='0' stop-color='${light}' stop-opacity='0.95'/><stop offset='0.45' stop-color='${light}' stop-opacity='0.5'/><stop offset='1' stop-color='${light}' stop-opacity='0'/></radialGradient>`
    + `<radialGradient id='${id}d' cx='50%' cy='96%' r='98%' fx='50%' fy='88%'><stop offset='0' stop-color='${light}'/><stop offset='0.42' stop-color='${body}'/><stop offset='1' stop-color='${deep}'/></radialGradient>`
    + `<linearGradient id='${id}s' x1='0' y1='0' x2='1' y2='0'><stop offset='0' stop-color='${stem[0]}'/><stop offset='0.32' stop-color='${stem[1]}'/><stop offset='0.62' stop-color='${stem[2]}'/><stop offset='1' stop-color='${stem[3]}'/></linearGradient>`
    + `<linearGradient id='${id}f' x1='0' y1='0' x2='1' y2='0'><stop offset='0' stop-color='${foot[1]}'/><stop offset='0.35' stop-color='${foot[0]}'/><stop offset='1' stop-color='${foot[1]}'/></linearGradient>`
    + `<radialGradient id='${id}v' cx='50%' cy='46%' r='72%'><stop offset='0.55' stop-color='#000' stop-opacity='0'/><stop offset='1' stop-color='#000' stop-opacity='0.16'/></radialGradient>`
    + `<filter id='${id}b' x='-60%' y='-200%' width='220%' height='500%'><feGaussianBlur stdDeviation='${n(1.7)}'/></filter>`
    + `<filter id='${id}h' x='-60%' y='-60%' width='220%' height='220%'><feGaussianBlur stdDeviation='${n(1.3)}'/></filter>`
    + `<filter id='${id}n' x='0' y='0' width='100%' height='100%'><feTurbulence type='fractalNoise' baseFrequency='${(0.9 / Math.max(0.6, u)).toFixed(2)}' numOctaves='2' seed='7'/><feColorMatrix values='0 0 0 0 0.45 0 0 0 0 0.42 0 0 0 0 0.38 0 0 0 0.11 0'/></filter>`
    + `</defs>`
    // The room: a wall falling off toward the table, the table, the line where they meet.
    + `<rect x='${x}' y='${y}' width='${size}' height='${n(74)}' fill='url(#${id}w)'/>`
    + `<rect x='${x}' y='${at(73)}' width='${size}' height='${n(27)}' fill='url(#${id}t)'/>`
    + `<rect x='${x}' y='${at(72.4)}' width='${size}' height='${n(1.6)}' fill='${deep}' opacity='0.18' filter='url(#${id}h)'/>`
    // Its light: on the wall behind it, in a pool on the table.
    + `<ellipse cx='${cx}' cy='${at(47)}' rx='${n(52)}' ry='${n(44)}' fill='url(#${id}g)'/>`
    + `<ellipse cx='${cx}' cy='${at(82)}' rx='${n(40)}' ry='${n(9)}' fill='url(#${id}g)'/>`
    // The foot, its contact shadow, the stem.
    + `<ellipse cx='${cx}' cy='${at(85.2)}' rx='${n(17)}' ry='${n(3)}' fill='#1b140c' opacity='0.42' filter='url(#${id}b)'/>`
    + `<ellipse cx='${cx}' cy='${at(83.6)}' rx='${n(14.5)}' ry='${n(3.5)}' fill='url(#${id}f)'/>`
    + `<ellipse cx='${cx}' cy='${at(82.5)}' rx='${n(14.5)}' ry='${n(3.2)}' fill='${foot[0]}'/>`
    + `<rect x='${(cx - 3.7 * u).toFixed(2)}' y='${at(52)}' width='${n(7.4)}' height='${n(31)}' rx='${n(1.4)}' fill='url(#${id}s)'/>`
    + `<rect x='${(cx - 3.7 * u).toFixed(2)}' y='${at(53)}' width='${n(7.4)}' height='${n(7)}' fill='${light}' opacity='0.55'/>`
    // The glass: lit from inside, brightest at its open rim, darkest at the crown's edge; one soft window highlight.
    + `<path d='M${(cx - 31 * u).toFixed(2)} ${at(54)}a${n(31)} ${n(30)} 0 0 1 ${n(62)} 0z' fill='url(#${id}d)'/>`
    + `<ellipse cx='${cx}' cy='${at(54)}' rx='${n(31)}' ry='${n(4.6)}' fill='${light}'/>`
    + `<ellipse cx='${cx}' cy='${at(54.6)}' rx='${n(26)}' ry='${n(3.1)}' fill='${body}' opacity='0.5'/>`
    + `<ellipse cx='${(cx - 12 * u).toFixed(2)}' cy='${at(35)}' rx='${n(8)}' ry='${n(3.2)}' fill='#fff' opacity='0.5' filter='url(#${id}h)' transform='rotate(-32 ${(cx - 12 * u).toFixed(2)} ${at(35)})'/>`
    + `<path d='M${(cx - 30.4 * u).toFixed(2)} ${at(52)}a${n(30.4)} ${n(29.4)} 0 0 1 ${n(60.8)} 0' fill='none' stroke='#fff' stroke-opacity='0.28' stroke-width='${n(0.5)}'/>`
    // The lens: a little falloff at the corners, a little grain.
    + `<rect x='${x}' y='${y}' width='${size}' height='${size}' fill='url(#${id}v)'/>`
    + `<rect x='${x}' y='${y}' width='${size}' height='${size}' filter='url(#${id}n)'/></g>`;
}
const text = (x: number, y: number, size: number, weight: number, fill: string, value: string, anchor = "start") =>
  `<text x='${x}' y='${y}' font-size='${size}' font-weight='${weight}' fill='${fill}' text-anchor='${anchor}'>${value}</text>`;

function sheet(body: string) {
  return `<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 ${SHEET.width} ${SHEET.height}' font-family='${FONT}'><rect width='${SHEET.width}' height='${SHEET.height}' fill='#ffffff'/>${body}</svg>`;
}
function header(brand: string, accent: string, search?: string) {
  return `<rect width='540' height='36' fill='#ffffff'/><line x1='0' y1='36' x2='540' y2='36' stroke='#eceef1'/>${text(24, 23, 13, 800, accent, brand)}`
    + (search ? `<rect x='150' y='8' width='210' height='21' rx='10.5' fill='#f1f3f5'/>${text(162, 22.5, 10, 500, "#3a3d42", search)}`
      : [L("조명", "Lighting"), L("가구", "Furniture"), L("패브릭", "Fabric")].map((label, index) => text(108 + index * 40, 23, 10, 500, "#4a4e55", label)).join(""))
    + text(516, 23, 10, 500, "#4a4e55", L("장바구니", "Cart"), "end");
}
function product(brand: string, accent: string, crumb: string, price: string, note: string) {
  const { photo } = SPOT;
  return sheet(header(brand, accent) + lamp(photo.x, photo.y, photo.width, "amber", "p")
    // The price sits a clear step under the name, so 버틀러's "살펴보는 중" tag above it never covers the name.
    + text(256, 70, 10, 500, "#8a9097", crumb) + text(256, 96, 19, 800, "#17191c", BROWSER.product)
    + text(256, 148, 22, 800, "#17191c", price) + text(256, 167, 10.5, 600, note.startsWith(L("무료", "Free")) ? "#1f8f5f" : "#8a5a1c", note)
    + text(256, 190, 10.5, 500, "#4a4e55", L("유리 갓 · 높이 24cm · 전구 포함", "Glass shade · 24 cm tall · Bulb included")) + text(256, 206, 10.5, 500, "#4a4e55", L("전구 색 2700K · 밝기 3단계", "2700K bulb · 3 brightness levels"))
    + L(`<rect x='256' y='222' width='150' height='34' rx='8' fill='${accent}'/>${text(331, 243.5, 11.5, 700, "#ffffff", "장바구니 담기", "middle")}`, `<rect x='256' y='222' width='150' height='34' rx='8' fill='${accent}'/>${text(331, 243.5, 11.5, 700, "#ffffff", "Add to cart", "middle")}`)
    + `<rect x='414' y='222' width='34' height='34' rx='8' fill='#ffffff' stroke='#dfe2e6'/><path d='M431 245l-6.2-5.9a3.7 3.7 0 0 1 5.3-5.2l.9.9.9-.9a3.7 3.7 0 0 1 5.3 5.2z' fill='none' stroke='#4a4e55' stroke-width='1.3'/>`);
}

const GLOWS: Glow[] = ["amber", "cream", "rose", "wood"];
export const PAGES = {
  mine: product(BROWSER.mine.shop, "#2b2f36", L("조명 › 무드등", "Lighting › Mood lamps"), BROWSER.mine.price, BROWSER.mine.note),
  other: product(BROWSER.other.shop, "#b4532a", L("홈 › 조명", "Home › Lighting"), BROWSER.other.price, BROWSER.other.note),
  search: sheet(header(BROWSER.search.shop, "#1f8f5f", BROWSER.search.query)
    + text(24, 64, 15, 800, "#17191c", `‘${BROWSER.search.query}’`) + text(24, 82, 10, 500, "#8a9097", BROWSER.search.count)
    + BROWSER.results.map(([name, price], index) => { const box = SPOT.result(index);
      return `<rect x='${box.x}' y='${box.y}' width='${box.width}' height='${box.height}' rx='8' fill='#ffffff' stroke='#eceef1'/>` + lamp(box.x, box.y, box.width, GLOWS[index]!, `r${index}`)
        + text(box.x + 9, box.y + 136, 10, 500, "#3a3d42", name) + text(box.x + 9, box.y + 155, 12.5, 800, "#17191c", price) + (index < 2 ? text(box.x + 9, box.y + 170, 8.5, 700, "#1f8f5f", L("무료 배송", "Free shipping")) : ""); }).join("")),
  found: product(BROWSER.found.shop, "#1f8f5f", L("조명 › 테이블 램프", "Lighting › Table lamps"), BROWSER.found.price, BROWSER.found.note),
} as const;

export const dataUrl = (svg: string) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
/** The picked element's crop (the photo), as the app would capture it. */
export const CROP = dataUrl(`<svg xmlns='http://www.w3.org/2000/svg' width='208' height='208' viewBox='0 0 208 208'>${lamp(0, 0, 208, "amber", "c")}</svg>`);
/** A 16px site icon. */
export const favicon = (color: string, letter: string) => dataUrl(`<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'><rect width='16' height='16' rx='4' fill='${color}'/><text x='8' y='11.5' font-size='9' font-weight='700' text-anchor='middle' fill='#fafafa' font-family='sans-serif'>${letter}</text></svg>`);
