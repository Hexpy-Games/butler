import { useCallback, useEffect, useRef, useState } from "react";
import { AppState } from "react-native";
import { useFocusEffect } from "expo-router";
import type { ConversationMessage, SessionView } from "../../../butler-protocol/src/index.ts";
import { GatewayError, type GatewayClient } from "../../../butler-protocol/src/client/index.ts";
import { useConversation } from "./live";
import { applyLiveEvent, mergeMessages } from "./sessionView";
import { cachedSessionView, rememberSessionView, saveSessionView, SESSION_PAGE } from "./sessionViewCache";

export function useSessionViewData(id: string | undefined) {
  const { client, pairing, reconcile, subscribe } = useConversation();
  const butlerId = pairing?.butlerId;
  const [view, setView] = useState(() => butlerId && id ? cachedSessionView(butlerId, id) : null);
  const [error, setError] = useState(false);
  const [loadingEarlier, setLoadingEarlier] = useState(false);
  const requestRef = useRef<(older?: boolean) => void>(() => {});
  const resumeEarlierRef = useRef<() => void>(() => {});
  useEffect(() => {
    const cached = butlerId && id ? cachedSessionView(butlerId, id) : null;
    setView(cached); setError(false); setLoadingEarlier(false);
    if (!client || !id) return;
    let current: SessionView | null = cached;
    let fresh = false;
    let closed = false, busy = false, pending = false, stalled = false, last = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const publish = (next: SessionView) => {
      current = next;
      setView(next);
      if (butlerId) rememberSessionView(butlerId, next);
    };
    const request = (older = false) => {
      if (older && !fresh) return;
      if (closed) return;
      const token = older && current?.message_window.has_more ? current.message_window.previous_cursor_token : undefined;
      if (older && (!token || busy || stalled)) return;
      if (!older) pending = true;
      if (busy || (!older && timer)) return;
      const delay = last + 1000 - Date.now();
      if (!older && delay > 0) {
        timer = setTimeout(() => { timer = undefined; request(); }, delay);
        return;
      }
      busy = true;
      if (!older) { pending = false; last = Date.now(); }
      setLoadingEarlier(older);
      const path = (cursor: string) => `/session-view?session_id=${encodeURIComponent(id)}${cursor}&limit=${SESSION_PAGE}`;
      // The server refuses a cursor after a few minutes. Without one it answers with the newest page, whose cursor restarts the walk back.
      void client.request<SessionView>(path(token ? `&before_cursor_token=${encodeURIComponent(token)}` : "")).catch(error => {
        if (!token || !(error instanceof GatewayError) || error.code !== "session_cursor_resync_required") throw error;
        return client.request<SessionView>(path(""));
      }).then(next => {
        if (closed) return;
        const kept = fresh ? null : (current?.messages ?? []).filter(m => next.messages.some(n => n.id === m.id));
        publish(kept ? { ...next, messages: mergeMessages(kept, next.messages) } : mergeSessionView(current, next, older));
        fresh = true;
        if (!older) stalled = false;
        setError(false);
      }).catch(() => { if (older) stalled = true; if (!closed && !current) setError(true); }).finally(() => {
        busy = false;
        if (!closed) setLoadingEarlier(false);
        if (pending) request();
      });
    };
    requestRef.current = request;
    resumeEarlierRef.current = () => { stalled = false; };
    const unsubscribe = subscribe(event => {
      if (!current) { request(); return; }
      const next = applyLiveEvent(current, event);
      if (next === "refetch") request();
      else if (next) publish(next);
    });
    request();
    return () => {
      if (butlerId && id) saveSessionView(butlerId, id);
      closed = true; clearTimeout(timer); unsubscribe();
      requestRef.current = () => {};
      resumeEarlierRef.current = () => {};
    };
  }, [butlerId, client, id, subscribe]);
  const seen = useRef(reconcile);
  useEffect(() => {
    if (seen.current === reconcile) return;
    seen.current = reconcile;
    requestRef.current();
  }, [reconcile]);
  const reload = useCallback(() => requestRef.current(), []);
  const loadEarlier = useCallback(() => requestRef.current(true), []);
  const resumeEarlier = useCallback(() => resumeEarlierRef.current(), []);
  return { view, error, loadingEarlier, reload, loadEarlier, resumeEarlier };
}

export function useSessionView(id: string | undefined) {
  const data = useSessionViewData(id);
  const { client } = useConversation();
  const turn = data.view?.latest_turn;
  useSessionRead(client, id, turn ? `${turn.id}:${turn.state}` : undefined);
  return data;
}

function mergeSessionView(previous: SessionView | null, next: SessionView, older: boolean): SessionView {
  if (!previous) return next;
  const answers = new Map([...(previous.question_answers ?? []), ...(next.question_answers ?? [])].map(answer => [answer.request_ref, answer]));
  if (older) return {
    ...previous, messages: mergeMessages(previous.messages, next.messages),
    question_answers: [...answers.values()],
    message_window: { ...previous.message_window, previous_cursor_token: next.message_window.previous_cursor_token, has_more: next.message_window.has_more },
  };
  const first = next.messages[0], last = next.messages.at(-1);
  const ids = new Set(next.messages.map(message => message.id));
  const retained = previous.messages.filter(message => ids.has(message.id)
    || !first || !last || before(message, first) || before(last, message));
  return {
    ...next, messages: mergeMessages(retained, next.messages),
    question_answers: [...answers.values()],
    message_window: retained.length ? {
      ...next.message_window, previous_cursor_token: previous.message_window.previous_cursor_token, has_more: previous.message_window.has_more,
    } : next.message_window,
  };
}

/** True when `a` sorts before `b` (cursor when both have one, else creation time). */
function before(a: ConversationMessage, b: ConversationMessage): boolean {
  return a.cursor !== undefined && b.cursor !== undefined ? a.cursor < b.cursor
    : !!a.created_at && !!b.created_at && a.created_at < b.created_at;
}

function useSessionRead(client: GatewayClient | null, id: string | undefined, turn: string | undefined) {
  const focused = useRef(false);
  const read = useCallback((leaving = false) => {
    if (id && (focused.current || leaving) && AppState.currentState === "active") {
      void client?.request(`/sessions/${encodeURIComponent(id)}/read`, { body: {} }).catch(() => {});
    }
  }, [client, id]);
  useFocusEffect(useCallback(() => {
    focused.current = true;
    read();
    const subscription = AppState.addEventListener("change", value => { if (value === "active") read(); });
    return () => { focused.current = false; subscription.remove(); read(true); };
  }, [read]));
  useEffect(() => {
    if (turn && ["delivered", "failed", "cancelled", "runtime_fault"].includes(turn.split(":").at(-1) ?? "")) read();
  }, [read, turn]);
}
