import { useState } from "react";
import type { ShowcaseMeta, ShowcaseRenderContext, ShowcaseStory } from "../../showcase";
import { ButtonContainer } from "../../components/ButtonContainer";
import { IconButton } from "../../components/IconButton";
import { Minus, Square, X } from "../../components/Icons";
import { Input } from "../../components/Input";
import { Switch } from "../../components/Switch";
import { FormSection } from "../FormSection";
import { SettingsField } from "../SettingsField";
import { SettingsHeader } from "../SettingsHeader";
import { SettingsNav } from "../SettingsNav";
import { ShellFrameDemo } from "../AdaptiveShell/fixtures/ShellFrameDemo";
import { NavRowSurface } from "../NavRow/fixtures/NavRowSurface";
import { SettingsShell } from "./SettingsShell";
import styles from "./SettingsShell.showcase.module.css";

export const meta: ShowcaseMeta = {
  title: "SettingsShell",
  category: "Settings & Forms",
  tags: ["settings", "shell", "page", "layout"],
  status: "stable",
};

const copy = {
  "en-US": {
    general: "General", region: "Language & region", servers: "Servers", mcp: "MCP", mcpDescription: "Manage MCP servers and their connection settings.",
    generalDescription: "Configure language, timezone, conversation input, and search defaults.",
    notifications: "Notifications", language: "Language", smartGroups: "Smart groups", replies: "New replies",
    server: "Server URL",
    minimize: "Minimize window", maximize: "Maximize window", close: "Close window",
  },
  "ko-KR": {
    general: "일반", region: "언어 및 지역", servers: "서버", mcp: "MCP", mcpDescription: "MCP 서버와 연결 정보를 관리합니다.",
    generalDescription: "언어, 시간대, 대화 입력과 검색 기본값을 설정합니다.",
    notifications: "알림", language: "언어", smartGroups: "스마트 그룹", replies: "새 답변",
    server: "서버 URL",
    minimize: "창 최소화", maximize: "창 최대화", close: "창 닫기",
  },
} as const;

function Page({ locale, page, windowed, onPage }: ShowcaseRenderContext & { page: "general" | "mcp"; windowed?: boolean; onPage?: (page: "general" | "mcp") => void }) {
  const text = copy[locale];
  const title = page === "general" ? text.general : text.mcp;
  const description = page === "general" ? text.generalDescription : text.mcpDescription;
  return (
    <div className={styles.showcaseFrame}>
      <SettingsShell
        windowControls={
          <ButtonContainer size="icon-sm">
            <IconButton label={text.minimize} onClick={() => {}}><Minus size="md" /></IconButton>
            <IconButton label={text.maximize} onClick={() => {}}><Square size="sm" /></IconButton>
            <IconButton label={text.close} onClick={() => {}}><X size="md" /></IconButton>
          </ButtonContainer>
        }
        windowed={windowed}
        pageTitle={title}
        pageDescription={description}
        pageKey={page}
        pageOrder={page === "general" ? 0 : 1}
        sidebar={<SettingsNav items={[
          { id: "general", label: text.general, active: page === "general", onSelect: onPage && (() => onPage("general")) },
          { id: "mcp", label: text.mcp, active: page === "mcp", onSelect: onPage && (() => onPage("mcp")) },
        ]} />}
        detailHeader={<SettingsHeader title={title} description={description} />}
        detail={page === "general" ? (
          <>
            <FormSection title={text.region}>
              <SettingsField id={`${locale}-language`} label={text.language} control={<Input id={`${locale}-language`} defaultValue="English" />} />
              <SettingsField id={`${locale}-groups`} label={text.smartGroups} control={<Switch id={`${locale}-groups`} defaultChecked />} />
            </FormSection>
            <FormSection title={text.notifications}>
              <SettingsField id={`${locale}-replies`} label={text.replies} control={<Switch id={`${locale}-replies`} />} />
            </FormSection>
          </>
        ) : (
          // The description repeats the page description: FormSection drops it; the title stays.
          <FormSection title={text.servers} description={description}>
            <SettingsField id={`${locale}-server`} label={text.server} control={<Input id={`${locale}-server`} defaultValue="http://127.0.0.1:8931" />} />
          </FormSection>
        )}
      />
    </div>
  );
}

export const stories: ShowcaseStory[] = [
  { name: "Start-aligned page (narrow PageContainer)", widths: ["app", "wide"], render: (context) => <Page {...context} page="general" /> },
  { name: "Settings window (windowed)", widths: ["app", "wide"], render: (context) => <Page {...context} page="general" windowed /> },
  { name: "Single card whose description repeats the page", render: (context) => <Page {...context} page="mcp" /> },
  {
    // Docked cards frame: the nav sits on the shell and takes its row fills. The
    // tinted surface stands in for the desktop vibrancy under the window.
    name: "Cards frame: nav fills follow the shell (macOS)",
    states: ["hover", "active", "selected"],
    widths: ["app", "wide"],
    render: ({ locale }) => (
      <NavRowSurface surface="tinted">
        <ShellFrameDemo locale={locale} frame="cards" view="settings" width={1100} height={640} platform="darwin" />
      </NavRowSurface>
    ),
  },
  {
    name: "Page transition (select a page: down rises, up drops; reduced motion fades)",
    widths: ["app", "wide"],
    render: (context) => <Navigable {...context} />,
  },
];

function Navigable(context: ShowcaseRenderContext) {
  const [page, setPage] = useState<"general" | "mcp">("general");
  return <Page {...context} page={page} onPage={setPage} />;
}
