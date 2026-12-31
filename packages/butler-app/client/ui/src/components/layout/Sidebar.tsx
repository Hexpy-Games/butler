import { ListSidebar } from "../lists/ListSidebar";

export function Sidebar({ floating }: { floating?: boolean }) {
  return <ListSidebar floating={floating} />;
}
