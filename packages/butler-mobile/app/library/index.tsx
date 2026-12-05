import { useCallback, useState } from "react";
import { router, useFocusEffect } from "expo-router";
import type { LibraryFacets } from "../../../butler-protocol/src/index.ts";
import { getAppCopy } from "../../../butler-i18n/src/index.ts";
import { useConversation } from "@/conversation/live";
import { icons, ListGroup, ListRow } from "@/ds";
import { useAppLocale } from "@/i18n";
import { libraryKindParams } from "@/library/libraryItems";
import { SettingsScreen } from "@/settings/layout";

const kinds = ["scrap", "artifact", "bookmark"] as const;
const kindIcons = { scrap: icons.Scrap, artifact: icons.FileText, bookmark: icons.Bookmark };

export default function Library() {
  const app = getAppCopy(useAppLocale());
  const { client } = useConversation();
  const [counts, setCounts] = useState<number[]>();
  useFocusEffect(useCallback(() => {
    if (!client) return;
    void Promise.all(kinds.map(k => client!.request<LibraryFacets>(`/library/facets?${libraryKindParams(k)}`).then(f => f.total)))
      .then(setCounts).catch(() => {});
  }, [client]));
  return <SettingsScreen title={app.library.title}>
    <ListGroup>{kinds.map((k, index) => <ListRow key={k} icon={kindIcons[k]} title={app.library.kinds[k]}
      meta={counts ? String(counts[index]) : undefined} navigates onPress={() => router.push(k === "artifact" ? "/library/artifact" : { pathname: "/library/[kind]", params: { kind: k } })} />)}</ListGroup>
  </SettingsScreen>;
}
