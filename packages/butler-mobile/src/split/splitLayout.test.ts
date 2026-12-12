// test-category: pure-logic
import { expect, test } from "bun:test";
import { splitLayout } from "./splitLayout";

test("windows under 600 pt stay single-stack; wider ones show the sidebar", () => {
  expect(splitLayout({ width: 599, height: 900, halfOpen: false, sidebarWidth: 304, hairline: 1, leadingInset: 0 }))
    .toEqual({ split: false });
  expect(splitLayout({ width: 600, height: 900, halfOpen: false, sidebarWidth: 304, hairline: 1, leadingInset: 0 }))
    .toEqual({ split: true, leftWidth: 304, separatorVisible: true });
  expect(splitLayout({ width: 951, height: 669, halfOpen: false, sidebarWidth: 304, hairline: 1, leadingInset: 84 }))
    .toEqual({ split: true, leftWidth: 388, separatorVisible: true });
});

test("a half-open fold between columns splits evenly; a tall half-open window keeps the sidebar", () => {
  expect(splitLayout({ width: 951, height: 669, halfOpen: true, sidebarWidth: 304, hairline: 1, leadingInset: 84 }))
    .toEqual({ split: true, leftWidth: 475, separatorVisible: false });
  expect(splitLayout({ width: 669, height: 951, halfOpen: true, sidebarWidth: 304, hairline: 1, leadingInset: 0 }))
    .toEqual({ split: true, leftWidth: 304, separatorVisible: true });
});
