// The game's own item and gate icons, as the server keeps them from DarkOrbit's CDN
// (`/api/icons/`). One the game has none for hides itself.

import { useState } from "react";

/** `item/<loot id>` or `gate/<gate id>`, as the API gives them. */
export const itemIcon = (loot: string) => `item/${loot}`;

/** Items the CDN has no icon for: never asked for. */
const NO_ICON = /^item\/(ability_|drone_formation_default$|ammunition_firework_ignite$)/;

/**
 * An icon at `px` pixels (24 in rows); the 100×100 art from 40 up. `label` names it for
 * screen readers; empty: it only decorates a name beside it.
 */
export function GameIcon({
  icon,
  px = 24,
  label = "",
}: {
  icon: string;
  px?: number;
  label?: string;
}) {
  const [failed, setFailed] = useState<string | null>(null);
  if (failed === icon || NO_ICON.test(icon)) return null;
  const size = icon.startsWith("item/") ? `?size=${px >= 40 ? 100 : 30}` : "";
  return (
    <img
      src={`/api/icons/${icon}${size}`}
      alt={label}
      aria-hidden={label ? undefined : true}
      width={px}
      height={px}
      loading="lazy"
      decoding="async"
      draggable={false}
      // The server answers an item it has no icon for with a transparent 1×1 image.
      onLoad={(e) => e.currentTarget.naturalWidth <= 1 && setFailed(icon)}
      onError={() => setFailed(icon)}
      className="shrink-0 object-contain"
      style={{ width: px, height: px }}
    />
  );
}
