import type { ShowcaseGuidance } from "../../showcase";
import { ICONS } from "../TabStrip/TabStrip.demo";
import { StartGrid, StartPage, StartSection, StartSiteTile } from "./StartPage";

// #region recipe: Shortcuts
function Shortcuts() {
  return <StartPage sparse>
    <StartSection>
      <StartGrid kind="tiles">
        <StartSiteTile title="Docs" iconSrc={ICONS.docs} onOpen={() => undefined} />
        <StartSiteTile title="Travel" folder={[{ name: "Maps", icon: ICONS.map }]} onOpen={() => undefined} />
      </StartGrid>
    </StartSection>
  </StartPage>;
}
// #endregion

export const guidance: ShowcaseGuidance = {
  purpose: "Show shortcuts, recent pages and pages Butler found in an empty browser tab.",
  whenToUse: ["A browser new tab with shortcuts and page previews"],
  whenNotToUse: [{ when: "A dated list of browsing history", use: "HistoryRow" }],
  recipes: [{ name: "Shortcuts", description: "A sparse new tab with one site tile and one folder tile.", render: () => <Shortcuts /> }],
  doDont: [
    {
      do: {
        caption: "Show only sections that have items; a new user sees the shortcut tiles alone.",
        render: () => <Shortcuts />,
      },
      dont: {
        caption: "An empty section title with nothing under it.",
        render: () => <StartPage><StartSection title="Continue"><StartGrid kind="pages">{null}</StartGrid></StartSection></StartPage>,
      },
    },
  ],
  content: ["Hide sections with no items.", "Use a short section title and keep the citation sentence beside its page."],
  accessibility: ["Tiles and cards have accessible names and keyboard focus.", "The conversation link is a separate button within the found card."],
  tokens: ["--surface-raised", "--focus-ring", "--motion-deliberate", "--motion-distance-md"],
};
