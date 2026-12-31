import { DropdownMenuItem, DropdownMenuSeparator, DropdownMenuShortcut } from "@/butler-ds";
import { browserCall, type BrowserSnapshot } from "./browserBridge";
import { PointMenu } from "./PointMenu";

export function PageMenu({ menu }: { menu: NonNullable<BrowserSnapshot["pageMenu"]> }) {
  return <PointMenu x={menu.x} y={menu.y} onClose={(target) => void browserCall("page-menu.close", {
    id: menu.id, outside: Boolean(target && !target.closest("#browser-page")),
  })}>
    {menu.items.map((item, index) => "separator" in item ? <DropdownMenuSeparator key={index} /> :
      <DropdownMenuItem key={item.id} disabled={!item.enabled} onSelect={() => void browserCall("page-menu.run", { id: menu.id, item: item.id })}>
        {item.label}{item.shortcut && <DropdownMenuShortcut>{item.shortcut}</DropdownMenuShortcut>}
      </DropdownMenuItem>)}
  </PointMenu>;
}
