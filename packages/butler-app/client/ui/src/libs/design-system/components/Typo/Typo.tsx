import type { DsBaseProps } from "../../lib/dsProps";
import type { HTMLAttributes, ReactNode, Ref } from "react";
import { layoutItemAttributes, splitLayoutItemProps, type LayoutItemProps } from "../Layout/itemProps";
import { textLang } from "../../lib/textLang";
import { isTextContent, textOf } from "./textContent";
import styles from "./Typo.module.css";

type TypoElement =
  | "h1"
  | "h2"
  | "h3"
  | "h4"
  | "h5"
  | "h6"
  | "div"
  | "p"
  | "span"
  | "label"
  | "code"
  | "pre"
  | "time";

export type TypoTone =
  | "primary"
  | "secondary"
  | "tertiary"
  | "disabled"
  | "danger"
  | "success"
  | "warning"
  | "inherit";
export type TypoWeight = "regular" | "medium" | "semibold";
export type TypoAlign = "start" | "center" | "end";
/** `5`: message-length blocks (a sent or queued user message) before "Show more". */
export type TypoLineClamp = 2 | 3 | 4 | 5;
/** `pre`: keep line breaks and spaces, wrap long lines anywhere (logs, raw payloads). */
export type TypoWrap = "normal" | "nowrap" | "anywhere" | "pre";
export type TypoNumeric = "tabular";

/** Text props shared by every Typo variant. None of them change the type scale. */
export interface TypoTextProps {
  /** Semantic text color. Omit to inherit the container color. */
  tone?: TypoTone;
  weight?: TypoWeight;
  align?: TypoAlign;
  /** One line with an ellipsis; the element becomes a block with `min-width: 0`. */
  truncate?: boolean;
  lineClamp?: TypoLineClamp;
  wrap?: TypoWrap;
  numeric?: TypoNumeric;
  /**
   * The text is an exact value (a command, path, URL or approval line): draw its own characters. Turns off the
   * body font's ligatures and contextual alternates, which draw `2x3` as `2×3` and `->` as `→`.
   */
  literal?: boolean;
  /** `control`: pad the first line so it centers on a control row (text beside an IconButton). */
  alignWith?: "control";
}

export interface TypoProps extends TypoTextProps, Omit<LayoutItemProps, "span">, DsBaseProps<HTMLAttributes<HTMLElement>> {
  children: ReactNode;
  as?: TypoElement;
  htmlFor?: string;
  dateTime?: string;
  /** DOM ref, e.g. to measure a clamped block before offering "Show more". */
  ref?: Ref<HTMLElement>;
}

function classNames(...values: Array<string | undefined>): string {
  return values.filter(Boolean).join(" ");
}

function createTypo(defaultAs: TypoElement, variantClassName: string) {
  return function TypoVariant(allProps: TypoProps) {
    const [item, {
      as: Component = defaultAs,
      className,
      children,
      tone,
      weight,
      align,
      truncate,
      lineClamp,
      wrap,
      numeric,
      literal,
      alignWith,
      ref,
      ...props
    }] = splitLayoutItemProps(allProps);
    const { className: itemClassName, ...itemAttributes } = layoutItemAttributes(item);
    return (
      <Component
        className={classNames(styles.typo, variantClassName, itemClassName, className)}
        data-tone={tone}
        data-weight={weight}
        data-align={align}
        data-truncate={truncate ? "true" : undefined}
        data-line-clamp={lineClamp}
        data-wrap={wrap}
        data-numeric={numeric}
        data-literal={literal ? "true" : undefined}
        data-align-with={alignWith}
        data-trim={isTextContent(children) ? "" : undefined}
        {...itemAttributes}
        lang={textLang(textOf(children))}
        {...props}
        // One ref type for every element the variant can render as.
        ref={ref as Ref<HTMLElement & HTMLLabelElement & HTMLTimeElement & HTMLPreElement & HTMLHeadingElement & HTMLParagraphElement & HTMLDivElement & HTMLSpanElement>}
      >
        {children}
      </Component>
    );
  };
}

export const H1 = createTypo("h1", styles.h1);
export const H2 = createTypo("h2", styles.h2);
export const H3 = createTypo("h3", styles.h3);
export const H4 = createTypo("h4", styles.h4);
export const H5 = createTypo("h5", styles.h5);
export const H6 = createTypo("h6", styles.h6);
export const Body = createTypo("p", styles.body);
export const Caption = createTypo("span", styles.caption);
export const Label = createTypo("label", styles.label);
export const Code = createTypo("code", styles.code);
/** Inherits the container's font size, weight and line-height; applies text props only. */
export const Text = createTypo("span", styles.text);

export const AppTitle = createTypo("span", styles["app-title"]);
export const PanelTitle = createTypo("span", styles["panel-title"]);
export const DashboardTitle = createTypo("span", styles["dashboard-title"]);
export const SectionTitle = createTypo("span", styles["section-title"]);
export const PanelSectionTitle = createTypo(
  "span",
  styles["panel-section-title"],
);
export const MetricValue = createTypo("span", styles["metric-value"]);

export const Typo = {
  H1,
  H2,
  H3,
  H4,
  H5,
  H6,
  Body,
  Caption,
  Label,
  Code,
  Text,
  AppTitle,
  PanelTitle,
  DashboardTitle,
  SectionTitle,
  PanelSectionTitle,
  MetricValue,
};

export default Typo;
