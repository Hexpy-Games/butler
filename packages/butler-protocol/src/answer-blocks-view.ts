import type { EpicsBlock, AnswerLeafBlock, CardItem, CardsBlock, GalleryBlock, ImageBlock } from "./app-contracts";

/** Signed gateway decoration remains outside the model-facing contract. */
export type AnswerCardView = CardItem & { image_url?: string };
export type AnswerCardsView = Omit<CardsBlock, "items"> & { items: AnswerCardView[] };
export type AnswerGalleryView = Omit<GalleryBlock, "items"> & {
  items: (GalleryBlock["items"][number] & { image_url?: string })[];
};
export type AnswerImageView = ImageBlock & { image_url?: string; image_width?: number; image_height?: number };
export type AnswerLeafView = Exclude<AnswerLeafBlock, CardsBlock | GalleryBlock | ImageBlock> | AnswerCardsView | AnswerGalleryView | AnswerImageView;
export type AnswerContainerView = { type: "columns" | "group"; id?: string; title?: string; blocks: AnswerLeafView[] }
  | { type: "tabs"; id?: string; title?: string; tabs: { label: string; blocks: AnswerLeafView[] }[] };
export type AnswerEpicsView = EpicsBlock;
export type ReportItemView = {
  id: string;
  kind: "weather" | "holiday" | "special_day" | "place" | "approval" | "question" | "proposal" | "session" | "epic" | "automation" | "mail";
  title: string;
  state?: string;
  tone?: "neutral" | "success" | "warning" | "danger";
  text?: string;
  at?: string;
  condition?: "clear" | "cloudy" | "fog" | "rain" | "sleet" | "snow" | "thunder";
  progress?: { value: number; max: number };
  ref?: Partial<Record<"ask_id" | "ask_session_id" | "session_id" | "message_id" | "project_id" | "epic_id" | "automation_id", string>>;
};
export type ReportGroupView = {
  key: "today" | "decide" | "chats" | "epics" | "schedules" | "mail";
  title: string;
  omitted?: number;
  items: ReportItemView[];
};
export type ReportBlockView = { type: "report"; summary: string; groups: ReportGroupView[] };
export type AnswerBlockView = AnswerLeafView | AnswerContainerView | AnswerEpicsView | ReportBlockView;
export type AnswerBlocksView = { v: 1 | 2; blocks: AnswerBlockView[] };
