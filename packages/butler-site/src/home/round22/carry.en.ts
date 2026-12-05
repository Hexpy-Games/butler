// The browser scene, as recorded in the real app (.proposal-shots/reference/carry-on-2,
// gpt-6.1-sol, 2026-11-18). Every line below is the app's or the model's own text from that run; only the timing is
// compressed. The sidebar chat hands the site work to a work session (the Steward); its work card steps through the
// plan, 버틀러's tabs show beside the conversation with the browser area closed, and the result comes back to the
// chat as the answer, ending at "작업 보기". There were no permission cards in the run.

export const CARRY = {
  title: "Which airlines allow my carry-on in the cabin",
  ask: "My carry-on is 55×40×20cm and 9kg. Can I take it into the cabin on Korean Air, Asiana and Ryanair?",
  askTime: "3:13 PM",
  // The first turn: one record (the hand-over), then the work card.
  first: { worked: "9s", time: "3:13 PM" },
  work: {
    title: "Check carry-on cabin rules by airline",
    // The card's status and its tail (the previous record fading upward, the latest, the hidden count), in order.
    stages: [
      { status: "Done 0/3 · Now: apply Korean Air and Asiana rules, apply Ryanair rules by option", previous: "", latest: "Review plan", hidden: 0, live: true },
      { status: "Done 0/3 · Now: apply Korean Air and Asiana rules, apply Ryanair rules by option", previous: "Review plan", latest: "Call worker · Wait for worker", hidden: 7, live: true },
      { status: "Done 1/3 · Now: apply Ryanair rules by option", previous: "", latest: "Check work progress · Wait for worker", hidden: 0, live: true },
      { status: "Done 3/3", previous: "Check work progress", latest: "Review results · Task review", hidden: 1, live: true },
      { status: "Completed · 3/3 steps", previous: "Check work progress", latest: "Review results · Done", hidden: 1, live: false },
    ],
    view: "View work",
  },
  // 버틀러's tabs (the rail), as titled in the run; the page frames are drawn plainly, not the sites' screens.
  tabs: {
    ryanair: { title: "Ryanair’s Bag Policy – Ryanair Help Centre", site: "help.ryanair.com" },
    koreanair: { title: "Carry-on baggage | Korean Air", site: "koreanair.com" },
    asiana: { title: "Carry-on Baggage│Asiana Airlines", site: "flyasiana.com" },
  },
  // The answer, as it streamed: the model's text deltas, in the order and pieces they arrived.
  deltas: ["**Korean Air and Asiana are fine", ", and Ryanair needs the ‘Priority & 2 Cabin Bags’ option", ".** I checked against", " economy class.\n\nKorean Air counts your personal", " bag's", " weight", " in the total, so the bag", " you bring", " alongside the carry-on", " has", " to be", " light. Ryanair's **‘10", "kg Check-in Bag’ is a checked option**,", " so buying it", " does not let you", " take the carry-on into the cabin.\n\nNote", " that the dimensions you gave", " must be **measured with the handle and", " wheels included**. They sit", " exactly at the limit, so if you measured the body only,", " measure the full", " outline", " once", " more.\n\nOfficial rules: [Korean Air](https://www.k", "oreanair.com/contents/plan-your-travel/baggage/carry-on", "-baggage) · [Asiana](https://flyasiana.com", "/C/KR/KO/contents/carry-on-baggage) · [", "Ryanair](https://help.ryanair.com/hc/en-g", "b/articles/12888036565521-Ryanair-s-Bag-Policy)"],
  table: {
    title: "Allowed in the cabin?",
    columns: ["Airline", "Verdict", "Rule applied · Notes"],
    rows: [
      ["Korean Air · Economy", "Yes", "Within 55×40×20cm. 10kg in total, personal bag included"],
      ["Asiana · Economy", "Yes", "Within 55×40×20cm and 10kg. One personal item allowed separately"],
      ["Ryanair", "Needs the Priority option", "Priority & 2 Cabin Bags: 55×40×20cm·10kg"],
      ["Ryanair · Free allowance", "No", "Only a small under-seat bag of 40×30×20cm"],
    ],
  },
  answer: { worked: "5s", time: "3:18 PM" },
  // The app's own words around them (ko.ts).
  app: { region: "Butler's tabs", close: "Close tab", more: (count: number) => `${count} more tabs · View in Browser`, agentUsing: "Butler is browsing", preparing: "Preparing answer cards", browser: "View browser · Butler is using it", artifacts: "Message results" },
} as const;
