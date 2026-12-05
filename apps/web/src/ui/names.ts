// Game ids as names for people. Pure, for the tests (`node --test`).

/** "alpha" as "Alpha". */
export const capitalize = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

/** `SPEED_BOOST` as "Speed boost". */
export const sentence = (snake: string) => capitalize(snake.toLowerCase().replaceAll("_", " "));

/** An item's short name: `ammunition_laser_mcb-50` is `MCB-50`. */
export const itemName = (id: string) => (id.split("_").pop() ?? id).toUpperCase();

/** `ship_aegis-plus` as "Aegis plus". */
export const shipName = (ship: string) =>
  capitalize(ship.replace(/^ship_/, "").replaceAll(/[-_]/g, " "));

/** A box type in words: `BONUS_BOX` is `Bonus box`; `FROM_SHIP`, what NPCs leave, a cargo box. */
export function boxName(name: string) {
  if (name === "FROM_SHIP") return "Cargo box";
  return /^[A-Z0-9_]+$/.test(name) && name.includes("_") ? sentence(name) : name;
}

/** An NPC's name without its decoration: `-=[ Saimon ]=-` is `Saimon`. */
export function npcName(name: string) {
  const inner = /[[{]\s*(.*?)\s*[\]}]/.exec(name);
  return inner?.[1] || name.trim();
}
