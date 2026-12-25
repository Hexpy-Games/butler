import type { PlanDocumentRecord } from "@/app/types.ts";
import { ListChecks, Space, Stack, SurfacePanel, Typo } from "@/butler-ds";
import { ProjectDocumentMarkdownContent } from "@/components/management/ProjectDocumentMarkdownContent.tsx";

export function PlanDocumentMessage({ plan, bubble = false }: { plan: PlanDocumentRecord; bubble?: boolean }) {
  return (
    <>
      {!bubble && <Space size="sm" />}
      <SurfacePanel
        aria-label={`Plan: ${plan.title}`}
        data-test-class="plan-document-message"
        elevation="subtle"
        role="region"
      >
        <Stack gap="md">
          <Stack as="header" align="row" cross="center" gap="sm">
            <ListChecks aria-hidden="true" size="md" />
            <Typo.Label as="span" grow minWidth="0" truncate>
              {plan.title}
            </Typo.Label>
          </Stack>
          <ProjectDocumentMarkdownContent markdown={plan.markdown ?? plan.body ?? ""} />
        </Stack>
      </SurfacePanel>
    </>
  );
}
