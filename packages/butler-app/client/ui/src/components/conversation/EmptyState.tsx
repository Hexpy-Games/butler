import { useActiveCanonEpic } from "../canon/useActiveCanonEpic.ts";
import { EpicEmptyState } from "./EpicEmptyState.tsx";
import { type WallpaperContentRect, PromptSuggestionList } from "@/butler-ds";
import { appCopy, getAppLocale } from "@/app/copy.ts";
import type { ActiveChatView, NewChatBriefingSuggestion } from "@/app/types.ts";
import { useButlerStore } from "@/app/store.ts";
import type { ButlerMarkTheme } from "@/butler-ds";
import butlerMarkDarkSrc from "@/assets/butler-mark-white.png";
import butlerMarkLightSrc from "@/assets/butler-mark.png";
import { activeProjectId } from "./composerProjectContext";
import { useNewChat } from "./useNewChat";
import { useLayoutEffect } from "react";
import { useNewChatStore } from "@/stores/newChatStore.ts";
import {
  fillComposerWithTemplate,
  generalFallbackSuggestions,
  projectFallbackSuggestions,
} from "./emptyStateSuggestions";

interface EmptyStateProps {
  onContentRect: (rect: WallpaperContentRect | undefined) => void;
  activeChat: ActiveChatView;
  isSending: boolean;
  markTheme: ButlerMarkTheme;
  onSend: (text: string) => void;
}

function newChatMomentLabel(): string {
  return new Intl.DateTimeFormat(getAppLocale(), {
    hour: "numeric",
    minute: "2-digit",
  }).format(new Date());
}

/**
 * Whether the empty state shows. A conversation that has something to show instead ends a landing's wait; the
 * loading state never does.
 */
export function useShowsEmptyState(hasContent: boolean, loading: boolean): boolean {
  useLayoutEffect(() => { if (hasContent) useNewChatStore.getState().arrive(); }, [hasContent]);
  return !hasContent && !loading;
}

export function EmptyState({
  onContentRect,
  activeChat,
  isSending,
  markTheme,
  onSend,
}: EmptyStateProps) {
  const epic = useActiveCanonEpic();
  const settings = useButlerStore((state) => state.settings);
  const navigation = useButlerStore((state) => state.navigation);
  const activeChatId = useButlerStore((state) => state.activeChatId);
  const projectId = activeProjectId(navigation, activeChatId);
  const isProjectNewChat = Boolean(projectId);
  const isGeneralNewChat = !projectId && !activeChat.project;
  const openSettings = useButlerStore((state) => state.openSettings);
  const isNewChat = isGeneralNewChat || isProjectNewChat;
  const read = useNewChat({
    general: !epic && isGeneralNewChat,
    projectId: epic ? undefined : projectId ?? undefined,
    language: settings.language,
  });
  const briefing = read?.briefing;
  const mailConnected = useNewChatStore((state) => state.mailConnected);
  const listed: Array<NewChatBriefingSuggestion & { open?: () => void }> = isProjectNewChat
    ? (briefing?.suggestions ?? projectFallbackSuggestions(activeChat.project))
    : (briefing?.suggestions ?? generalFallbackSuggestions());
  // Until there is mail, connecting it leads the cards Butler has not written itself.
  const offersMail = isGeneralNewChat && read?.mailConnected === false
    && briefing?.source.content_origin === "heuristic_fallback";
  const withMail = offersMail ? [
    { id: "connect-mail", ...appCopy.briefing.mailSuggestion, text: "", open: () => openSettings("connections") },
    ...listed.filter((suggestion) => suggestion.id !== "daily-news"),
  ].slice(0, 4) : listed;
  // No cards before the first answer, so none moves under the pointer; connecting mail takes only its card away.
  const suggestions = isNewChat && !read ? []
    : mailConnected ? withMail.filter((suggestion) => suggestion.id !== "connect-mail") : withMail;
  const description = briefing?.description;
  const titleIconSrc =
    markTheme === "dark" ? butlerMarkDarkSrc : butlerMarkLightSrc;
  const momentLabel = (read?.live ? briefing?.moment : undefined) ?? newChatMomentLabel();
  // The title keeps its line, empty, until there is an answer: it never changes in front of the user.
  // 버틀러's own title is its name; without a briefing the general screen asks instead.
  const unread = activeChatId === "general" ? appCopy.interfaceTemplates.homeTitle : activeChat.title;
  const title = !isNewChat ? activeChat.title : read ? (briefing?.title ?? unread) : "\u00a0";

  if (epic) return <EpicEmptyState title={epic.epic.title}
    caption={appCopy.canon.epicCaption(epic.group || appCopy.canon.backlog)} onContentRect={onContentRect} />;
  return (
    <PromptSuggestionList
      title={title}
      description={description}
      onContentRect={onContentRect}
      moment={momentLabel}
      titleIcon={<img alt="" draggable={false} src={titleIconSrc} />}
      suggestions={suggestions.map(({ template, open, ...suggestion }) => ({
        ...suggestion,
        disabled: isSending,
        onSelect: open ?? (() =>
          template
            ? fillComposerWithTemplate(suggestion.text)
            : onSend(suggestion.text)),
      }))}
    />
  );
}
