import { useEffect, useRef, useState } from "react";
import { addressFor, defaultAddress } from "../../../../../../butler-i18n/src/index.ts";
import type { FirstRunLanguage } from "@/app/firstRunSetup.ts";
import { notifyError } from "@/app/notifications.ts";
import type { Personalization } from "./usePersonalization";
import type { FirstRunScreens } from "./useFirstRunScreens";

/** The user's name and form of address: prefilled from what is stored, saved on Next. */
export function useFirstRunNames({ stored, language, screens, saveFailed }: {
  stored: Personalization;
  language: FirstRunLanguage;
  screens: FirstRunScreens;
  saveFailed: string;
}) {
  const { view } = stored;
  const [name, setName] = useState("");
  const [called, setCalled] = useState("");
  const touched = useRef({ name: false, called: false });
  useEffect(() => {
    if (!view) return;
    if (!touched.current.name) setName(view.profile.principal_name);
    if (!touched.current.called) setCalled(view.profile.preferred_address);
  }, [view]);
  const profile = { principal_name: name.trim(), preferred_address: called.trim() };
  const inFlight = useRef(false);
  const [saving, setSaving] = useState(false);
  /** A stored address that was never read and never typed over is left alone. */
  const update = () => view || touched.current.called ? profile : { principal_name: profile.principal_name };
  async function save(): Promise<void> {
    if (inFlight.current || !profile.principal_name) return;
    inFlight.current = true;
    setSaving(true);
    const still = screens.here();
    try {
      await stored.save({ profile: update() });
      if (still()) screens.go("memory");
    } catch (error) {
      notifyError(error, saveFailed, { id: "first-run-names" });
    } finally {
      inFlight.current = false;
      setSaving(false);
    }
  }
  return {
    name,
    called,
    setName: (value: string) => { touched.current.name = true; setName(value); },
    setCalled: (value: string) => { touched.current.called = true; setCalled(value); },
    /** What Butler calls the user when the address field stays empty. */
    fallback: defaultAddress(name, language),
    /** Made from what is stored: titles use only a name that was saved. */
    address: view ? addressFor(view.profile, language) : "",
    saving,
    save: () => void save(),
  };
}
