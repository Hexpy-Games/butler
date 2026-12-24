import type { AnsweredUserQuestions, ConversationMessage, UserQuestion, UserQuestionAnswer } from "../../../butler-protocol/src/index.ts";

export interface QuestionDraft { id: string; selected: number[]; text: string; other: string; skipped: boolean }

export function answerOptions(q: UserQuestion) {
  return q.kind === "text" ? [] : q.options.filter(o => !o.kind || o.kind === "answer" || o.kind === "password_setup");
}
export function answerWire(questions: readonly UserQuestion[], answers: readonly QuestionDraft[]): UserQuestionAnswer[] {
  return questions.map(q => {
    const a = answers.find(a => a.id === q.id);
    const options = answerOptions(q);
    return { id: q.id, selected: a?.selected.flatMap(i => options[i] && options[i].kind !== "password_setup" ? [options[i].id] : []) ?? [],
      custom: a?.other.trim() || a?.text.trim() || null, skipped: a?.skipped ?? true };
  });
}

export type ConversationRow = ConversationMessage | { id: string; questionAnswer: AnsweredUserQuestions };

export function withQuestionAnswers(
  messages: ConversationMessage[], answers: readonly AnsweredUserQuestions[], visible: (message: ConversationMessage) => boolean,
): ConversationRow[] {
  const firstAssistant = new Map<string, string>();
  const lastMessage = new Map<string, string>();
  const previousMessage = new Map<string, string | undefined>();
  for (const [index, message] of messages.entries()) {
    if (message.turn_id) lastMessage.set(message.turn_id, message.id);
    if (message.turn_id && message.role === "assistant" && !firstAssistant.has(message.turn_id)) {
      firstAssistant.set(message.turn_id, message.id);
    }
    previousMessage.set(message.id, messages[index - 1]?.id);
  }
  const after = new Map<string | undefined, ConversationRow[]>();
  const replaced = new Set<string>();
  for (const answer of answers) {
    if (answer.response.status !== "answered") continue;
    const id = previousMessage.has(answer.followup_message_id) ? previousMessage.get(answer.followup_message_id)
      : firstAssistant.get(answer.source_turn_id) ?? lastMessage.get(answer.source_turn_id) ?? messages.at(-1)?.id;
    replaced.add(answer.followup_message_id);
    const rows = after.get(id) ?? [];
    rows.push({ id: answer.request_ref, questionAnswer: answer });
    after.set(id, rows);
  }
  return [...(after.get(undefined) ?? []), ...messages.flatMap(message => [message, ...(after.get(message.id) ?? [])])]
    .filter(row => "questionAnswer" in row || (!replaced.has(row.id) && visible(row)));
}
