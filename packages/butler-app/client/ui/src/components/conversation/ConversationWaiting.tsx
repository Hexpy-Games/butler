import { useEffect, useState } from "react";
import { useComputerConnections } from "@/app/computerEvents";
import { useButlerStore } from "@/app/store";
import { sessionFromNavigation } from "@/app/utils";
import { Spinner, Stack } from "@/butler-ds";

const NOTICEABLE_WAIT_MS = 1_000;

/** A chat with nothing to show yet: marked once the wait is noticeable, unless the connection notice already says why. */
export function ConversationWaiting() {
  const [noticeable, setNoticeable] = useState(false);
  const computerId = useButlerStore(state => sessionFromNavigation(state.navigation, state.activeChatId)?.computer_id);
  const unreachable = useComputerConnections(state => computerId !== undefined && state.states[computerId] === "unreachable");
  useEffect(() => {
    const timer = setTimeout(() => setNoticeable(true), NOTICEABLE_WAIT_MS);
    return () => clearTimeout(timer);
  }, []);
  return noticeable && !unreachable ? <Stack fill justify="center" cross="center"><Spinner /></Stack> : null;
}
