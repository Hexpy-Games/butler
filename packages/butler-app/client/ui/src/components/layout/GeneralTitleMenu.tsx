import { useState } from "react";
import { projectSpace } from "@/app/space/projection";
import { useButlerStore } from "@/app/store";
import { GeneralChannelMenu } from "../space/GeneralChannelMenu";

/** The general chat has no list row: its actions are in its title. */
export function GeneralTitleMenu() {
  const row = useButlerStore(state => projectSpace(state.navigation).get("s:general"));
  const [open, setOpen] = useState(false);
  return row ? <GeneralChannelMenu row={row} open={open} onOpenChange={setOpen} /> : null;
}
