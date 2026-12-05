// The browser section's everyday case. Its order is the owner's (2026-12-05: the
// request, 버틀러's question "몇 명이서 먹을 건가요?" as the app's question card, "4명", the search, the recipe back with
// photos), and its screens follow the owner's own run of this request in the app (four screenshots, 2026-12-05):
// the work card stepping through the plan, 버틀러's tabs beside the conversation while it browses, then the answer
// (text, the "실제 레시피와 완성 사진" cards, the recipe, the document and "작업 보기" rows).
//
// What is the run's and what is not:
// - The recipe (quantities, steps, the tip) is the app's own answer to this request in that run. "3~4인분" reads
//   "4인분" here, to follow the answer given on the card. The run's personal tone and the user's name are left out.
// - The question card is not from the run: 버틀러 did not ask. It is shown as the owner wants it to behave.
// - The two source pages are invented (example hosts); the run's were real sites, whose names and photos are not ours
//   to show.
// - Photos (./recipe/plate.jpg, pot.jpg): generated pictures (owner 2026-12-06: "사진을 그냥 ai로 생성해서 쓰자"), made
//   with Codex's image generation; no downloaded material, so no credit line. The 공공누리 photos used before are gone.
//   tab-a.jpg and tab-b.jpg are the two invented pages as small pictures, drawn from these photos (scratch script).
import plate from "./recipe/plate.jpg";
import pot from "./recipe/pot.jpg";

export const RECIPE = {
  title: "Weekend galbijjim recipe",
  ask: "I want to make galbijjim this weekend. Find me a recipe.",
  askTime: "11:14 PM",
  // The app's question card (ask_user): one single-choice question answers at once when an option is picked.
  question: { id: "servings", header: "Servings", text: "How many people will be eating?", type: "single" as const, options: [{ label: "2 people" }, { label: "4 people" }, { label: "6 or more" }] },
  picked: 1,
  // ko.ts interfaceDetails.questionPanel / questionAnswer.
  panelLabels: { review: "In review", send: "Send", next: "Next", back: "Back", skip: "Skip", skipped: "Skipped", later: "Answer later", pending: "Answer pending", other: "Other…", recommended: "Recommended", working: "Running", select: "Optional" },
  answerLabels: { answered: "Answered", skipped: "Skipped", message: "Answered by message" },
  first: { worked: "8s", time: "11:14 PM" },
  // The work card, in the words the run's card showed.
  work: {
    title: "Beef galbijjim recipe",
    stages: [
      { status: "Done 0/2 · Now: check recipes and reference photos", previous: "", latest: "Review plan", hidden: 0, live: true },
      { status: "Done 0/2 · Now: check recipes and reference photos", previous: "Review plan", latest: "Call worker · Wait for worker", hidden: 3, live: true },
      { status: "Done 1/2 · Now: review results", previous: "", latest: "Check work progress · Wait for worker", hidden: 0, live: true },
      { status: "Completed · 2/2 steps", previous: "Review results", latest: "Review completion · Done", hidden: 1, live: false },
    ],
  },
  tabs: {
    a: { title: "How to make beef galbijjim : Jipbap Notes", site: "bapsang.example" },
    b: { title: "Galbijjim with radish | Weekend Table", site: "jumalsiktak.example" },
  },
  deltas: ["I put together a **beef galbijjim for four**", " that you can", " make in", " an ordinary pot.", " The reference photos", " are the finished dishes", " from the two source recipes,", " and the shopping list", " and cooking steps", " are saved in your Library."],
  cards: {
    title: "The actual recipes and finished photos",
    items: [
      { title: "Jipbap Notes · Beef galbijjim", text: "Galbijjim braised in a soy sauce marinade with grated pear and onion.", site: "bapsang.example", photo: plate.src },
      { title: "Weekend Table · Galbijjim with radish", text: "Galbijjim cooked with radish, carrot and shiitake cut in big pieces.", site: "jumalsiktak.example", photo: pot.src },
    ],
  },
  recipe: {
    title: "Beef galbijjim",
    meta: "Serves 4 · Ordinary pot · About 2 hours with prep",
    ingredients: "1kg beef short ribs for braising, 300g radish, 1 carrot, 4 shiitake mushrooms, 500mL water",
    sauce: "6 tbsp soy sauce, ½ pear and ½ onion (grated), 1 tbsp sugar, 2 tbsp rice wine, 1 tbsp minced garlic, a little pepper, 1 tbsp sesame oil",
    how: "Method",
    steps: [
      "Soak the ribs in cold water for about 30 minutes, then blanch them in freshly boiled water for 5 minutes and rinse off the residue on the bones.",
      "Put the ribs, the water and the marinade, minus the sesame oil, in a pot and bring to a boil. Once it boils, turn the heat to medium-low, cover and cook for 50 to 60 minutes, until the ribs are tender.",
      "Add the radish, carrot and shiitake in big pieces and cook 20 to 25 minutes more. When a chopstick slides into the meat easily, take off the lid and reduce the sauce to taste, then turn off the heat and add the sesame oil.",
    ],
    labels: { ingredients: "Ingredients", sauce: "Marinade" },
  },
  document: "Beef galbijjim",
  // The document pane's words: ko.ts documents (saved, versions, originalChat, export) and common close. "고기와 채소"
  // is the first ingredient line's name in the run's own document, and "참고한 실제 레시피와 완성 사진" its last heading (owner's
  // screenshot, 2026-12-06). The intro line is written for this scene.
  doc: { saved: "Saved", versions: "Versions", originalChat: "Original chat", export: "Remove", close: "Close", main: "Meat and vegetables", intro: "A beef galbijjim for four, made in an ordinary pot. The shopping list and the cooking steps are in one place.", sources: "The actual recipes referred to, and their finished photos" },
  answer: { worked: "12s", time: "11:21 PM" },
  app: { region: "Butler's tabs", close: "Close tab", more: (count: number) => `${count} more tabs · View in Browser`, agentUsing: "Butler is browsing", browser: "View browser · Butler is using it" },
} as const;
