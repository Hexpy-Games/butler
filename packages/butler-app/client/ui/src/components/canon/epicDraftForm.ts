import type { CanonAttachment, CanonPlan, EpicDraft, EpicDraftBody, EpicTag } from "@/app/canonApi.ts";

/** What the new task dialog holds. */
export interface EpicForm { title: string; description: string; plan: string | null; assignee: string | null; tags: EpicTag[] }

export const isBlank = (form: EpicForm): boolean => !form.title.trim() && !form.description.trim();

export const draftBody = (form: EpicForm): EpicDraftBody => ({ title: form.title, description: form.description, plan_id: form.plan,
  assignee: form.assignee, tags: form.tags.map(tag => tag.id) });

export const sameForm = (a: EpicForm, b: EpicForm): boolean => JSON.stringify(draftBody(a)) === JSON.stringify(draftBody(b));

/** A plan or a tag that no longer exists is dropped. */
export function formFromDraft({ body }: EpicDraft, plans: CanonPlan[], tags: EpicTag[]): EpicForm {
  return { title: body.title, description: body.description, assignee: body.assignee,
    plan: plans.some(plan => plan.id === body.plan_id) ? body.plan_id : null,
    tags: body.tags.flatMap(id => tags.filter(tag => tag.id === id)) };
}

/** One entry per file, the later one winning. */
export const mergeFiles = (files: CanonAttachment[], added: CanonAttachment[]): CanonAttachment[] =>
  [...new Map([...files, ...added].map(file => [file.file_id, file])).values()];
