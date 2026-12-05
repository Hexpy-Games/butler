// The 갈비찜 scene's words: Korean (recipe.ko.ts) or English (recipe.en.ts), by the page's language.
import { EN } from "../../lang";
import { RECIPE as en } from "./recipe.en";
import { RECIPE as ko } from "./recipe.ko";

export const RECIPE = (EN ? en : ko) as unknown as typeof ko;
