import type { PlanDocumentRecord } from "@/app/types.ts";
import { ListChecks, MessageCard } from "@/butler-ds";
import { ProjectDocumentMarkdownContent } from "@/components/management/ProjectDocumentMarkdownContent.tsx";

export function PlanDocumentMessage({ plan }: { plan: PlanDocumentRecord }) {
  return (
    <MessageCard
      aria-label={`Plan: ${plan.title}`}
      data-test-class="plan-document-message"
      role="region"
      icon={<ListChecks size="lg" />}
      title={plan.title}
    >
      <ProjectDocumentMarkdownContent markdown={plan.markdown ?? plan.body ?? ""} />
    </MessageCard>
  );
}
