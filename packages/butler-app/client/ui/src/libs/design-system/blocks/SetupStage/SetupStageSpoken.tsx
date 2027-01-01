import { useState } from "react";
import { Typo } from "../../components/Typo";
import { dsClass } from "../../lib/internal";
import styles from "./SetupStage.module.css";

const quoted = (line: string) => `“${line}”`;

/**
 * The spoken lines of a step: every line holds the space, only the current one is shown and read. The live region
 * gets a line when `at` changes; a change of its text alone (a name being typed) empties it, which is not announced.
 */
export function SetupStageSpoken({ lines, at }: { lines: string[]; at: number }) {
  const line = lines[at] ?? "";
  const [heard, setHeard] = useState({ at, line: "" });
  if (heard.at !== at) setHeard({ at, line });
  else if (heard.line && heard.line !== line) setHeard({ at, line: "" });
  return (
    <>
      <div className={styles.spoken}>
        {lines.map((entry, index) => (
          <Typo.Body aria-hidden={index !== at} as="p" className={dsClass(styles.said)} data-said={index === at ? "true" : undefined} key={index}>
            {quoted(entry)}
          </Typo.Body>
        ))}
      </div>
      <span aria-live="polite" className="sr-only">{heard.line ? quoted(heard.line) : ""}</span>
    </>
  );
}
