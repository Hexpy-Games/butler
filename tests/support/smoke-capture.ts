/**
 * One switch for every smoke and App flow. BUTLER_SMOKE_CAPTURE=1 (DS review runs) writes
 * screenshots and runs every locale/theme/size cell. Unset (CI and local default), smokes run
 * behavior checks only: no captures, no PNG writes, and only the first (default) cell of each
 * capture matrix.
 */
export const smokeCapture = process.env.BUTLER_SMOKE_CAPTURE === "1";

/** Every cell for capture runs; only the first (default) cell otherwise. */
export function captureCells<T>(cells: readonly T[]): T[] {
  return smokeCapture ? [...cells] : cells.slice(0, 1);
}
