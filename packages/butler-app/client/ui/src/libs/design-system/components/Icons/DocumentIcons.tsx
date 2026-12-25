import {
  Heading01Icon, Heading02Icon, Heading03Icon, LeftToRightBlockQuoteIcon, LeftToRightListBulletIcon, LeftToRightListNumberIcon,
  SourceCodeIcon, TextBoldIcon, TextIcon,
} from "@hugeicons/core-free-icons";
import { createIcon } from "./iconBase";

/** Document formatting icons. */
export const Bold = createIcon(TextBoldIcon);
export const Heading = createIcon(Heading01Icon);
export const Heading1 = Heading;
export const Heading2 = createIcon(Heading02Icon);
export const Heading3 = createIcon(Heading03Icon);
export const ListBullet = createIcon(LeftToRightListBulletIcon);
export const ListNumber = createIcon(LeftToRightListNumberIcon);
export const Quote = createIcon(LeftToRightBlockQuoteIcon);
export const CodeBlock = createIcon(SourceCodeIcon);
export const Paragraph = createIcon(TextIcon);
