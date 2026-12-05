import { useEffect, useState } from "react";
import { Platform, ScrollView, useWindowDimensions, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { Stack } from "expo-router";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import type { LibraryArtifactType, LibraryFacets, LibraryItem } from "../../../butler-protocol/src/index.ts";
import { useConversation } from "@/conversation/live";
import { ListGroup, ListGroupItem, ListRow, Surface, Text, useHeaderOptions, useTokens } from "@/ds";
import { useAppLocale, useMobileCopy } from "@/i18n";
import { ArtifactRow } from "@/library/ArtifactRow";
import { FilterMenu } from "@/library/FilterMenu";
import { LibraryItemActions } from "@/library/LibraryItemActions";
import { libraryQuery, libraryTarget } from "@/library/libraryItems";
import { useLibraryItems } from "@/library/useLibraryItems";
import { openResult } from "@/outputs/openResult";
import { LoadState } from "@/settings/layout";

export default function Artifacts() {
  const locale = useAppLocale(), app = getAppCopy(locale), M = useMobileCopy(), t = useTokens();
  const { access, client, reconcile } = useConversation();
  const { width } = useWindowDimensions();
  const insets = useSafeAreaInsets(), gutter = t.length("--adaptive-page-gutter");
  const gap = t.length("--space-2"), maxWidth = (width - insets.left - insets.right - 2 * gutter - gap) / 2;
  const [query, setQuery] = useState(""), [q, setQ] = useState("");
  const [type, setType] = useState<LibraryArtifactType>();
  const [session, setSession] = useState<{ id: string; title: string }>();
  const [facets, setFacets] = useState<LibraryFacets>();
  const [selected, select] = useState<LibraryItem | null>(null);
  useEffect(() => { const timer = setTimeout(() => setQ(query), 300); return () => clearTimeout(timer); }, [query]);
  const { items, loading, failed, more, reload, hasMore } = useLibraryItems("artifact", q, type, session?.id);
  useEffect(() => {
    if (!client) return;
    let active = true;
    void client.request<LibraryFacets>(`/library/facets?${libraryQuery("artifact", q, "", type, session?.id)}`)
      .then(next => { if (active) setFacets(next); }).catch(() => {});
    return () => { active = false; };
  }, [client, q, type, session, reconcile]);

  const copy = app.library, all = { value: "", label: copy.kinds.all }, now = new Date();
  const types = facets?.types ?? [], sessions = facets?.sessions ?? [];
  return <Surface variant="base" grow edges={["left", "right"]}>
    <Stack.Screen options={{ ...useHeaderOptions(), title: copy.kinds.artifact, headerSearchBarOptions: {
      placeholder: copy.search, hideWhenScrolling: false, onChangeText: e => setQuery(e.nativeEvent.text),
    } }} />
    <ScrollView contentInsetAdjustmentBehavior="automatic" contentContainerStyle={{ paddingHorizontal: gutter, paddingTop: gutter, paddingBottom: gutter + (Platform.OS === "android" ? insets.bottom : 0), gap: t.length("--space-6") }}>
      <View style={{ flexDirection: "row", gap }}>
        <FilterMenu label={copy.type} value={type ?? ""} display={type ? copy.types[type] : copy.type} maxWidth={maxWidth}
          options={[all, ...types.map(({ type, count }) => ({ value: type, label: `${copy.types[type]} · ${count}` }))]}
          onChange={value => setType(types.find(option => option.type === value)?.type)} />
        <FilterMenu label={copy.session} value={session?.id ?? ""} display={session?.title ?? copy.session} maxWidth={maxWidth}
          options={[all, ...sessions.map(({ id, title, count }) => ({ value: id, label: `${title} · ${count}` }))]}
          onChange={value => setSession(sessions.find(option => option.id === value))} />
      </View>
      <ListGroup>
        {!items.length && (failed || loading) ? <LoadState error={failed} onRetry={reload} /> : <>
          {items.map(item => {
            const target = libraryTarget(item);
            return <ArtifactRow key={item.id} item={item} access={access} locale={locale} now={now} onLongPress={() => select(item)}
              onPress={target && access ? () => openResult(target, access, M.outputs.loadFailed, app) : undefined} />;
          })}
          {!items.length ? <ListGroupItem><Text variant="caption">{q || type || session ? copy.noMatches : copy.noItems}</Text></ListGroupItem> : null}
        </>}
        {hasMore ? <ListRow title={app.common.more} accent disabled={loading} onPress={more} /> : null}
      </ListGroup>
    </ScrollView>
    <LibraryItemActions item={selected} onClose={() => select(null)} onChanged={reload} />
  </Surface>;
}
