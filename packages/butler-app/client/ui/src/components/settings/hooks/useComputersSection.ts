import { useState } from "react";
import { useComputerChanges } from "@/app/computerEvents.ts";
import { notifyStatus } from "@/app/notifications.ts";
import type { Computer } from "../computersApi";
import { useComputers } from "./useComputers";

export type ComputersSectionState = ReturnType<typeof useComputersSection>;

export function useComputersSection() {
  const computers = useComputers();
  const requested = useComputerChanges((state) => state.signIn);
  const requestedSetup = useComputerChanges((state) => state.setup);
  const [adding, setAdding] = useState(false);
  const [editing, setEditing] = useState<Computer | null>(null);
  const [aiFor, setAiFor] = useState<Computer | null>(null);
  const [setupFor, setSetupFor] = useState<Computer | null>(null);
  const [removing, setRemoving] = useState<{ computer: Computer; forget: boolean; unreachable: boolean } | null>(null);

  function added(computer: Computer, failure?: string) {
    setEditing(null);
    void computers.refresh();
    if (failure) notifyStatus(failure, { id: "computers", tone: "error" });
    else if (editing && computer.model_source === "chatgpt" && (editing.model_source !== "chatgpt" || !computer.ai_connected)) {
      setAiFor(computer);
    }
  }

  function openSetup(computer: Computer) {
    setSetupFor(computer);
  }

  function setupClosed() {
    setAdding(false);
    setSetupFor(null);
    useComputerChanges.setState(({ revision }) => ({ setup: null, revision: revision + 1 }));
  }

  function aiClosed() {
    void computers.refresh();
    setAiFor(null);
    useComputerChanges.setState({ signIn: null });
  }

  async function confirmRemove(forget: boolean, force: boolean) {
    if (!removing) return;
    const { computer } = removing;
    setRemoving(null);
    if (await computers.remove(computer, forget, force) === "unreachable") {
      setRemoving({ computer, forget, unreachable: true });
    }
  }

  return { computers, adding, setAdding, editing, setEditing, aiFor: aiFor ?? requested, removing, setRemoving, added, aiClosed, setupFor: setupFor ?? requestedSetup, openSetup, setupClosed, confirmRemove };
}
