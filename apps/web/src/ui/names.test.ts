import assert from "node:assert/strict";
import { test } from "node:test";
import { boxName, capitalize, itemName, npcName, sentence, shipName } from "./names.ts";

void test("ids as names", () => {
  assert.equal(capitalize("alpha"), "Alpha");
  assert.equal(sentence("SPEED_BOOST"), "Speed boost");
  assert.equal(itemName("ammunition_laser_mcb-50"), "MCB-50");
  assert.equal(shipName("ship_aegis-plus"), "Aegis plus");
  assert.equal(boxName("BONUS_BOX"), "Bonus box");
  assert.equal(boxName("FROM_SHIP"), "Cargo box");
  assert.equal(boxName("Pumpkin"), "Pumpkin");
  assert.equal(npcName("-=[ Saimon ]=-"), "Saimon");
});
