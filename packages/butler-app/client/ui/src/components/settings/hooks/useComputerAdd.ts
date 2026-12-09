import { useRef, useState } from "react";
import { apiErrorCode, apiErrorLine } from "@/app/api.ts";
import { appCopy } from "@/app/copy.ts";
import { notifyError } from "@/app/notifications.ts";
import { addFailure, hostTarget, validateComputerForm, type ComputerFieldError, type ComputerForm } from "../computerAddErrors";
import type { ComputerEnvironmentRow } from "../ComputerEnvironmentFields";
import type { ComputerModelSource } from "../computerTypes";
import { addComputer, checkHostKey, editComputer, startComputer, type Computer } from "../computersApi";

export function useComputerAdd(onAdded: (computer: Computer, failure?: string) => void, clearPassword: () => void) {
  const [progress, setProgress] = useState<string>();
  const [error, setError] = useState<ComputerFieldError | null>(null);
  const running = useRef(false);
  const busy = progress !== undefined;

  function reset() {
    setProgress(undefined);
    setError(null);
  }

  async function submit(form: ComputerForm, modelSource: ComputerModelSource, rows: ComputerEnvironmentRow[], editing?: Computer, defaultModel?: string) {
    if (running.current) return;
    const validation = validateComputerForm(form);
    setError(validation);
    if (validation) {
      clearPassword();
      return;
    }

    running.current = true;
    const copy = appCopy.computers;
    const target = hostTarget(form);
    const environment = rows.map(({ id, name, value, saved }) =>
      saved && id === name && value === "" ? { name } : { name, value });
    try {
      let computer: Computer;
      try {
        if (!editing) {
          setProgress(copy.form.progress.checking);
          await checkHostKey(target);
        }
        const installingKey = form.auth === "password" && Boolean(form.password);
        const input = {
          ...target, name: form.name.trim(), folder: form.folder.trim(), model_source: modelSource, environment, environment_text: form.environmentText,
          ...(installingKey ? { password: form.password, managed_key: true } : {}),
          ...(editing && defaultModel && defaultModel !== editing.default_model ? { default_model: defaultModel } : {}),
        };
        setProgress(editing ? appCopy.settings.security.working : installingKey ? copy.form.installingKey : copy.form.progress.registering);
        computer = await (editing ? editComputer(editing.id, input) : addComputer(input));
      } finally {
        clearPassword();
      }
      if (editing) {
        onAdded(computer);
        return;
      }
      setProgress(copy.form.progress.starting);
      let failure: string | undefined;
      try {
        const started = await startComputer(computer.id);
        computer = started.computer ?? computer;
      } catch (error) {
        failure = addFailure(apiErrorCode(error))?.message ?? copy.errors.startFailed;
      }
      onAdded(computer, failure);
    } catch (error) {
      const code = apiErrorCode(error);
      if (editing && code === "remote_model_sync_failed") {
        onAdded(editing, copy.model.syncFailed);
        return;
      }
      if (editing && code === "remote_env_sync_failed") {
        onAdded(editing, copy.form.environment.syncFailed);
        return;
      }
      const fieldError = addFailure(code, apiErrorLine(error));
      setError(fieldError);
      if (!fieldError) notifyError(error, copy.errors.addFailed, { id: "computers" });
    } finally {
      running.current = false;
      setProgress(undefined);
    }
  }

  return { progress, busy, error, submit, reset };
}
