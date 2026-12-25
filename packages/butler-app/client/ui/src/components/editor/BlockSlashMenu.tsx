import { useEffect, useRef, useState } from "react";
import { $getNodeByKey, $getSelection, $isRangeSelection, $isTextNode, COMMAND_PRIORITY_CRITICAL, KEY_ARROW_DOWN_COMMAND, KEY_ARROW_UP_COMMAND,
  KEY_ENTER_COMMAND, KEY_ESCAPE_COMMAND, mergeRegister, type LexicalCommand } from "lexical";
import { $isCodeNode } from "@lexical/code-core";
import { useLexicalComposerContext } from "@lexical/react/LexicalComposerContext";
import { appCopy, useAppLocale } from "@/app/copy.ts";
import { useButlerStore } from "@/app/store";
import { appShellTheme } from "@/app/utils";
import { Popover, PopoverAnchor, PopoverContent, SuggestionItemRow, SuggestionList } from "@/butler-ds";
import { afterComposition, isComposerComposing } from "../conversation/editor/composition";
import { mentionAnchorRect } from "../conversation/editor/mentionToken";
import { $applyBlock, BLOCKS, type BlockType } from "./editorBlocks.ts";

const LIST_ID = "block-slash-list";

/** A `/word` that is all of its block, with the caret at its end. */
function $slashToken(): { key: string; query: string } | null {
  const selection = $getSelection();
  if (!$isRangeSelection(selection) || !selection.isCollapsed()) return null;
  const node = selection.anchor.getNode();
  if (!$isTextNode(node) || $isCodeNode(node.getParent()) || node.getParent()?.getChildrenSize() !== 1) return null;
  const text = node.getTextContent();
  if (!text.startsWith("/") || selection.anchor.offset !== text.length) return null;
  return { key: node.getKey(), query: text.slice(1) };
}

const matching = (query: string) => BLOCKS.filter(item => appCopy.canon.editor[item.label].toLowerCase().includes(query.toLowerCase()));

function useSlashToken() {
  const [editor] = useLexicalComposerContext();
  const [token, setToken] = useState<{ key: string; query: string } | null>(null);
  useEffect(() => editor.registerUpdateListener(({ editorState }) => {
    const next = editorState.read(() => $slashToken());
    setToken(current => (current?.key === next?.key && current?.query === next?.query ? current : next));
  }), [editor]);
  return token;
}

/** Typing `/` at the start of an empty block lists the block types; the text after it is the query. */
export function BlockSlashMenu() {
  useAppLocale();
  const [editor] = useLexicalComposerContext();
  const token = useSlashToken();
  const settings = useButlerStore(state => state.settings);
  const [dismissed, setDismissed] = useState(false);
  const [active, setActive] = useState(0);
  const items = token ? matching(token.query) : [];
  const open = Boolean(token) && !dismissed && items.length > 0;
  useEffect(() => { if (!token) setDismissed(false); }, [token]);
  useEffect(() => setActive(0), [token?.query, token?.key]);
  const choose = (type: BlockType) => {
    afterComposition(editor, () => {
      editor.update(() => {
        const now = $slashToken();
        const node = now && $getNodeByKey(now.key);
        if (!node) return;
        const parent = node.getParentOrThrow();
        node.remove();
        parent.select();
        $applyBlock(editor, type);
      });
      editor.focus();
    });
  };
  const latest = useRef({ open, items, active, choose });
  latest.current = { open, items, active, choose };
  useSlashKeys(latest, setActive, setDismissed);
  useComboboxAttributes(open ? `${LIST_ID}-${active}` : null);
  const anchor = useRef({ getBoundingClientRect: () => new DOMRect() });
  if (!token) return null;
  anchor.current = { getBoundingClientRect: () => mentionAnchorRect(editor, { key: token.key, start: 0, end: 0, query: "" }) };
  return <Popover open={open}>
    <PopoverAnchor virtualRef={anchor} />
    <PopoverContent side="bottom" align="start" sideOffset={6} density="list" presentation="popover" theme={appShellTheme(settings)}
      onOpenAutoFocus={event => event.preventDefault()} onCloseAutoFocus={event => event.preventDefault()}
      onInteractOutside={event => { if (!editor.getRootElement()?.contains(event.target as Node)) setDismissed(true); }}>
      <SuggestionList id={LIST_ID} label={appCopy.canon.editor.blocks}>
        {items.map(({ type, label, Icon }, index) => <SuggestionItemRow key={type} id={`${LIST_ID}-${index}`} icon={<Icon size="md" />}
          title={appCopy.canon.editor[label]} query={token.query} active={index === active} onSelect={() => choose(type)} />)}
      </SuggestionList>
    </PopoverContent>
  </Popover>;
}

/** While the menu is open the editor points at the list and its highlighted row, like a combobox field. */
function useComboboxAttributes(activeOptionId: string | null) {
  const [editor] = useLexicalComposerContext();
  useEffect(() => {
    const root = editor.getRootElement();
    if (!root || !activeOptionId) return;
    root.setAttribute("aria-controls", LIST_ID);
    root.setAttribute("aria-activedescendant", activeOptionId);
    return () => { root.removeAttribute("aria-controls"); root.removeAttribute("aria-activedescendant"); };
  }, [activeOptionId, editor]);
}

type SlashState = { open: boolean; items: ReturnType<typeof matching>; active: number; choose: (type: BlockType) => void };

/** Keys go to the open menu before the editor's own Enter and arrows; keys while the IME composes never do. */
function useSlashKeys(state: { current: SlashState }, setActive: (update: (index: number) => number) => void, setDismissed: (value: boolean) => void) {
  const [editor] = useLexicalComposerContext();
  useEffect(() => {
    const handle = <T extends KeyboardEvent | null>(command: LexicalCommand<T>, act: (menu: SlashState) => void) =>
      editor.registerCommand(command, (event: T) => {
        const menu = state.current;
        if (!menu.open || !event || event.isComposing || event.keyCode === 229 || isComposerComposing(editor)) return false;
        if (event.key === "Enter" && (event.shiftKey || event.metaKey || event.ctrlKey || event.altKey)) return false;
        act(menu);
        event.preventDefault();
        event.stopPropagation();
        return true;
      }, COMMAND_PRIORITY_CRITICAL);
    const move = (step: number) => (menu: SlashState) => setActive(index => (index + step + menu.items.length) % menu.items.length);
    return mergeRegister(
      handle(KEY_ARROW_DOWN_COMMAND, move(1)),
      handle(KEY_ARROW_UP_COMMAND, move(-1)),
      handle(KEY_ENTER_COMMAND, menu => { const item = menu.items[menu.active]; if (item) menu.choose(item.type); }),
      handle(KEY_ESCAPE_COMMAND, () => setDismissed(true)),
    );
  }, [editor, setActive, setDismissed, state]);
}
