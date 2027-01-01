import { useAppLocale } from "@/app/copy.ts";
import { Typo } from "@/butler-ds";
import { relativeAge } from "@/app/utils";
import { useMinuteClock } from "@/app/space/minute-clock";

/** When the row last changed; it rests in the trailing slot. */
export function SpaceRowTime({ at }: { at: string }) {
  const locale = useAppLocale();
  useMinuteClock(true);
  return (
    <Typo.Caption as="time" dateTime={at} numeric="tabular" tone="secondary" wrap="nowrap" title={new Date(at).toLocaleString(locale)}>
      {relativeAge(at)}
    </Typo.Caption>
  );
}
