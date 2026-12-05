// The scenes' words: Korean (copy.ko.ts) or English (copy.en.ts), by the page's language.
import { EN } from "../lang";
import * as en from "./copy.en";
import * as ko from "./copy.ko";

type Copy = typeof ko;
const copy = (EN ? en : ko) as unknown as Copy;
export const TABS = copy.TABS;
export const APP = copy.APP;
export const MAIL = copy.MAIL;
export const BROWSER = copy.BROWSER;
export const PROJECT = copy.PROJECT;
export const TAB_LABELS = copy.TAB_LABELS;
