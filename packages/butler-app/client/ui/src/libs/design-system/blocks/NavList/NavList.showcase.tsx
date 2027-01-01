import { useState } from "react";
import type { ShowcaseMeta, ShowcaseRenderContext, ShowcaseStateMatrix, ShowcaseStory } from "../../showcase";
import { DropdownMenuItem } from "../../components/DropdownMenu";
import { IconButton } from "../../components/IconButton";
import { ArrowLeft, Briefcase, Folder, LayoutDashboard, ListChecks, ListFilter, MoreHorizontal, Plus, Search } from "../../components/Icons";
import { NavRowSwap } from "../NavRow";
import { SidebarShell } from "../SidebarShell";
import { Column, LIST_COPY } from "./fixtures";
import { NavAttentionBadge, NavDropPanel, NavDropPanelItem, NavListAdd, NavListBar, NavListBarButton, NavListGroup, NavListHeading, NavListRow, NavListSection, NavListStatus, NavListTitle } from "./index";
import styles from "./NavList.showcase.module.css";

export const meta: ShowcaseMeta = {
  title: "NavList",
  category: "Navigation",
  tags: ["navigation", "list", "sidebar", "column", "section", "status", "drop"],
  status: "beta",
};

type Locale = ShowcaseRenderContext["locale"];
const none = () => undefined;

function Time({ children, more }: { children: string; more: string }) {
  return <NavRowSwap rest={<time>{children}</time>}><IconButton label={more}><MoreHorizontal size="md" /></IconButton></NavRowSwap>;
}

function Contents({ locale }: { locale: Locale }) {
  const text = LIST_COPY[locale];
  const [plan, setPlan] = useState(true);
  const [ideas, setIdeas] = useState(false);
  return (
    <>
      <NavListGroup title={text.works} actions={<IconButton label={text.add}><Plus size="md" /></IconButton>}>
        <NavListSection icon={<ListChecks />} title={text.plan} expanded={plan} onToggle={() => setPlan(!plan)}>
          {text.rows.map(([status, title, name], index) => (
            <NavListRow key={title} indent={1} mark={<NavListStatus status={status} />} description={name} title={title} active={index === 1} onClick={none} />
          ))}
        </NavListSection>
        <NavListSection icon={<Folder />} title={text.ideas} expanded={ideas} onToggle={() => setIdeas(!ideas)}>
          <NavListAdd indent={1} label={text.add} onClick={none} />
        </NavListSection>
      </NavListGroup>
      <NavListGroup title={text.chats}>
        <NavListRow title={text.talks[0]} unread={text.unread} actions={<Time more={text.more}>{text.times[0]}</Time>} onClick={none} />
        <NavListRow title={text.talks[1]} actions={<Time more={text.more}>{text.times[1]}</Time>} onClick={none} />
      </NavListGroup>
    </>
  );
}

function ProjectColumn({ locale }: ShowcaseRenderContext) {
  const text = LIST_COPY[locale];
  return (
    <div className={styles.window}>
      <SidebarShell surface="list" scrollFade={false} ariaLabel={text.project}
        titlebar={<NavListTitle menuLabel={text.switch} menu={text.others.map((name) => <DropdownMenuItem key={name}>{name}</DropdownMenuItem>)}
          tools={<><IconButton label={text.filter}><ListFilter size="md" /></IconButton><IconButton label={text.search}><Search size="md" /></IconButton></>}>{text.project}</NavListTitle>}
        header={<NavListBar>
          <NavListBarButton icon={<ArrowLeft />} label={text.projects} onClick={none} />
          <NavListBarButton icon={<LayoutDashboard />} label={text.dashboard} active onClick={none} />
        </NavListBar>}>
        <Contents locale={locale} />
      </SidebarShell>
    </div>
  );
}

function Days({ locale }: ShowcaseRenderContext) {
  const text = LIST_COPY[locale];
  return (
    <Column>
      <NavListHeading>{text.today}</NavListHeading>
      <NavListRow title={text.talks[0]} active unread={text.unread} actions={<Time more={text.more}>{text.times[0]}</Time>} onClick={none} />
      <NavListRow title={text.talks[1]} actions={<NavAttentionBadge>{text.waiting}</NavAttentionBadge>} onClick={none} />
      <NavListHeading>{text.yesterday}</NavListHeading>
      <NavListRow title={text.talks[2]} detail={text.detail} actions={<Time more={text.more}>{text.times[2]}</Time>} onClick={none} />
    </Column>
  );
}

function DropDemo({ locale }: ShowcaseRenderContext) {
  const text = LIST_COPY[locale];
  const [at, setAt] = useState<{ anchor: Element; y: number } | null>(null);
  return (
    <Column>
      <div draggable onDragStart={(event) => setAt({ anchor: event.currentTarget, y: event.clientY })} onDragEnd={() => setAt(null)}>
        <NavListRow title={text.talks[0]} onClick={none} />
      </div>
      {at ? (
        <NavDropPanel title={text.move} anchor={at.anchor} pointerY={at.y}>
          {text.others.map((name) => <NavDropPanelItem key={name} icon={<Briefcase size="md" />} label={name} onDrop={() => setAt(null)} />)}
        </NavDropPanel>
      ) : null}
    </Column>
  );
}

export const stories: ShowcaseStory[] = [
  { name: "A project: works by plan, then conversations", widths: ["375", "app"], states: ["scroll", "sticky"], render: (context) => <ProjectColumn {...context} /> },
  { name: "Conversations by day", widths: ["375", "app"], render: (context) => <Days {...context} /> },
  { name: "Drag a row: where it can go", widths: ["app", "wide"], states: ["drag"], render: (context) => <DropDemo {...context} /> },
];

export const stateMatrix: ShowcaseStateMatrix = {
  states: ["default", "hover", "focus-visible"],
  variants: ["Row", "Selected", "In a section"],
  render: ({ locale, variant }) => {
    const text = LIST_COPY[locale];
    return <NavListRow title={text.talks[1]} active={variant === "Selected"} indent={variant === "In a section" ? 1 : 0}
      mark={variant === "In a section" ? <NavListStatus status="in_progress" /> : undefined} actions={<Time more={text.more}>{text.times[1]}</Time>} onClick={none} />;
  },
};
