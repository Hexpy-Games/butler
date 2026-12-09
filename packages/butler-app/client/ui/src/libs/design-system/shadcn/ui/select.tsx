import type { DsBaseProps } from "../../lib/dsProps";
import * as React from "react";
import * as SelectPrimitive from "@radix-ui/react-select";

import { cn } from "../../lib/utils";
import { usePopperExitFreezeRef } from "../../lib/popperExit";
import { floatingContentCollisionPadding } from "../../lib/floatingConstraints";
import {
  ChevronDownIcon,
  CheckIcon,
  ChevronUpIcon,
} from "../../components/Icons";
import { tintedGlassSurfaceClassName } from "../../components/TintedGlass";
import { PillButton } from "../../components/PillButton";
import styles from "../../components/Select/Select.module.css";
import { useComposedRefs } from "../../lib/composeRefs";
import { DEFAULT_OVERLAY_PRESENTATION, useSheetPresentation, type OverlayPresentation } from "../../lib/presentation";
import { PresentedSheetHandle, presentedSheetBodyClassName, sheetContentProps } from "../../components/BottomSheet/SheetPresentation";

function Select({
  ...props
}: DsBaseProps<React.ComponentPropsWithoutRef<typeof SelectPrimitive.Root>>) {
  return <SelectPrimitive.Root data-slot="select" {...props} />;
}

function SelectGroup({
  className,
  ...props
}: DsBaseProps<React.ComponentPropsWithoutRef<typeof SelectPrimitive.Group>>) {
  return (
    <SelectPrimitive.Group
      data-slot="select-group"
      className={cn("scroll-my-1 p-1", className)}
      {...props}
    />
  );
}

function SelectValue({
  icon,
  children,
  ...props
}: DsBaseProps<React.ComponentPropsWithoutRef<typeof SelectPrimitive.Value>> & {
  /** Decorative glyph before the value (a ProviderLogo); needs `children` as the value text. */
  icon?: React.ReactNode;
}) {
  return (
    <SelectPrimitive.Value data-slot="select-value" {...props}>
      {icon && children != null ? (
        <span className={styles.valueWithIcon}>
          <span aria-hidden="true" className={styles.valueIcon} data-slot="select-value-icon">{icon}</span>
          {children}
        </span>
      ) : children}
    </SelectPrimitive.Value>
  );
}

function SelectTrigger({
  className,
  size = "default",
  children,
  ...props
}: DsBaseProps<React.ComponentPropsWithoutRef<typeof SelectPrimitive.Trigger>> & {
  size?: "default" | "sm";
}) {
  return (
    <SelectPrimitive.Trigger
      data-slot="select-trigger"
      data-size={size}
      className={cn(styles.trigger, className)}
      {...props}
    >
      {children}
      <SelectPrimitive.Icon asChild>
        <ChevronDownIcon />
      </SelectPrimitive.Icon>
    </SelectPrimitive.Trigger>
  );
}

/**
 * A plain button styled exactly like `SelectTrigger`, for select-like controls
 * that open a custom popover (for example a searchable list) instead of a
 * Radix Select menu. The value stays left-aligned before the plain chevron.
 */
const SelectButton = React.forwardRef<
  HTMLButtonElement,
  DsBaseProps<React.ButtonHTMLAttributes<HTMLButtonElement>> & {
    /** How many values are chosen (a filter with 2 tags): an accent badge, and the trigger reads as active. */
    count?: number;
    size?: "default" | "sm";
  }
>(function SelectButton({ className, children, type = "button", count, size = "default", ...props }, ref) {
  const active = count != null && count > 0;
  return (
    <button
      ref={ref}
      type={type}
      data-slot="select-trigger"
      data-size={size === "sm" ? "sm" : undefined}
      data-active={active ? "true" : undefined}
      className={cn(styles.trigger, className)}
      {...props}
    >
      <span data-slot="select-value">{children}</span>
      {active ? <span className={styles.count} data-slot="select-count">{count}</span> : null}
      <ChevronDownIcon aria-hidden="true" />
    </button>
  );
});

function SelectPillTrigger({
  children,
  icon,
  ...props
}: Omit<DsBaseProps<React.ComponentPropsWithoutRef<typeof SelectPrimitive.Trigger>>, "asChild"> & {
  icon?: React.ReactNode;
}) {
  return (
    <SelectPrimitive.Trigger asChild {...props}>
      <PillButton surface="glass" icon={icon}>{children}</PillButton>
    </SelectPrimitive.Trigger>
  );
}

function SelectContent({
  className,
  ref,
  children,
  position = "item-aligned",
  align = "center",
  presentation = DEFAULT_OVERLAY_PRESENTATION,
  onKeyDown,
  ...props
}: DsBaseProps<React.ComponentPropsWithoutRef<typeof SelectPrimitive.Content>> & {
  ref?: React.Ref<HTMLDivElement>;
  /** `auto`: a BottomSheet below 768px. `sheet`: always. `popover`: anchored (the app-wide default). */
  presentation?: OverlayPresentation;
}) {
  const contentRef = usePopperExitFreezeRef(ref);
  const surfaceRef = React.useRef<HTMLDivElement | null>(null);
  const sheetRef = useComposedRefs<HTMLDivElement>(ref, surfaceRef);
  if (useSheetPresentation(presentation)) {
    return (
      <SelectPrimitive.Portal>
        <SelectPrimitive.Content ref={sheetRef} data-slot="select-content" position="popper" {...props} {...sheetContentProps(className, onKeyDown)}>
          <PresentedSheetHandle surfaceRef={surfaceRef} />
          <SelectPrimitive.Viewport data-position="popper" className={cn(styles.viewport, presentedSheetBodyClassName)}>
            {children}
          </SelectPrimitive.Viewport>
        </SelectPrimitive.Content>
      </SelectPrimitive.Portal>
    );
  }
  return (
    <SelectPrimitive.Portal>
      <SelectPrimitive.Content
        ref={contentRef}
        data-slot="select-content"
        data-glass="popover"
        data-radius="popover"
        data-align-trigger={position === "item-aligned"}
        className={cn(tintedGlassSurfaceClassName, styles.content, className)}
        position={position}
        align={align}
        collisionPadding={floatingContentCollisionPadding()}
        onKeyDown={onKeyDown}
        {...props}
      >
        <SelectScrollUpButton />
        <SelectPrimitive.Viewport
          data-position={position}
          className={styles.viewport}
        >
          {children}
        </SelectPrimitive.Viewport>
        <SelectScrollDownButton />
      </SelectPrimitive.Content>
    </SelectPrimitive.Portal>
  );
}

function SelectLabel({
  className,
  ...props
}: DsBaseProps<React.ComponentPropsWithoutRef<typeof SelectPrimitive.Label>>) {
  return (
    <SelectPrimitive.Label
      data-slot="select-label"
      className={cn(styles.label, className)}
      {...props}
    />
  );
}

function SelectItem({
  className,
  children,
  icon,
  ...props
}: DsBaseProps<React.ComponentPropsWithoutRef<typeof SelectPrimitive.Item>> & {
  /** Decorative glyph before the option text (a ProviderLogo); kept out of the item text. */
  icon?: React.ReactNode;
}) {
  return (
    <SelectPrimitive.Item
      data-slot="select-item"
      data-has-icon={icon ? "true" : undefined}
      className={cn(styles.item, className)}
      {...props}
    >
      <span className={styles.indicator}>
        <SelectPrimitive.ItemIndicator>
          <CheckIcon />
        </SelectPrimitive.ItemIndicator>
      </span>
      {icon ? <span aria-hidden="true" className={styles.itemIcon} data-slot="select-item-icon">{icon}</span> : null}
      <SelectPrimitive.ItemText>{children}</SelectPrimitive.ItemText>
    </SelectPrimitive.Item>
  );
}

function SelectSeparator({
  className,
  ...props
}: DsBaseProps<React.ComponentPropsWithoutRef<typeof SelectPrimitive.Separator>>) {
  return (
    <SelectPrimitive.Separator
      data-slot="select-separator"
      className={cn(styles.separator, className)}
      {...props}
    />
  );
}

function SelectScrollUpButton({
  className,
  ...props
}: DsBaseProps<React.ComponentPropsWithoutRef<typeof SelectPrimitive.ScrollUpButton>>) {
  return (
    <SelectPrimitive.ScrollUpButton
      data-slot="select-scroll-up-button"
      className={cn(styles.scrollButton, className)}
      {...props}
    >
      <ChevronUpIcon />
    </SelectPrimitive.ScrollUpButton>
  );
}

function SelectScrollDownButton({
  className,
  ...props
}: DsBaseProps<React.ComponentPropsWithoutRef<typeof SelectPrimitive.ScrollDownButton>>) {
  return (
    <SelectPrimitive.ScrollDownButton
      data-slot="select-scroll-down-button"
      className={cn(styles.scrollButton, className)}
      {...props}
    >
      <ChevronDownIcon />
    </SelectPrimitive.ScrollDownButton>
  );
}

export {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectScrollDownButton,
  SelectScrollUpButton,
  SelectSeparator,
  SelectButton,
  SelectTrigger,
  SelectPillTrigger,
  SelectValue,
};
