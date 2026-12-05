// The 캐리어 scene's words: Korean (carry.ko.ts) or English (carry.en.ts), by the page's language.
import { EN } from "../lang";
import { CARRY as en } from "./carry.en";
import { CARRY as ko } from "./carry.ko";

export const CARRY = (EN ? en : ko) as unknown as typeof ko;
