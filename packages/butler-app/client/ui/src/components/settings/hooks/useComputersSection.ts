import { useState } from "react";
import { useComputerChanges } from "@/app/computerEvents.ts";
import { notifyStatus } from "@/app/notifications.ts";
import type { Computer } from "../computersApi";
import { useComputers } from "./useComputers";

export type ComputersSectionState = ReturnType<typeof useComputersSection>;

export function useComputersSection() {
  const computers = useComputers();
  const requested = useComputerChanges((state) => state.signIn);
  const [adding, setAdding] = useState(false);
  const [editing, setEditing] = useState<Computer | null>(null);
  const [aiFor, setAiFor] = useState<Computer | null>(null);
  const [setupFor, setSetupFor] = useState<{ computer: Computer; phase: "chatgpt" | "model" } | null>(null);
  const [removing, setRemoving] = useState<{ computer: Computer; forget: boolean; unreachable: boolean } | null>(null);

  function added(computer: Computer, failure?: string) {
    setAdding(false);
    setEditing(null);
    void computers.refresh();
    if (failure) notifyStatus(failure, { id: "computers", tone: "error" });
    else if (!editing) openSetup(computer);
    else if (computer.model_source === "chatgpt" && (editing.model_source !== "chatgpt" || !computer.ai_connected)) {
      setAiFor(computer);
    }
  }

  function openSetup(computer: Computer) {
    setSetupFor({ computer, phase: computer.model_state === "chatgpt_sign_in" ? "chatgpt" : "model" });
  }

  function setupClosed() {
    void computers.refresh();
    setSetupFor(null);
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

  return { computers, adding, setAdding, editing, setEditing, aiFor: aiFor ?? requested, removing, setRemoving, added, aiClosed, setupFor, openSetup, setupClosed, confirmRemove };
}
