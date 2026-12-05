import assert from "node:assert/strict";
import { test } from "node:test";
import {
  compact,
  dhm,
  duration,
  hm,
  hms,
  minSec,
  num,
  since,
  timeLeft,
  uptime,
  utcClock,
} from "./format.ts";

void test("numbers in full are grouped, short ones keep four digits", () => {
  assert.equal(num(1234567.4), "1,234,567");
  assert.equal(compact(9999), "9,999");
  assert.equal(compact(12_345), "12.3K");
  assert.equal(compact(2_400_000), "2.4M");
});

void test("durations in each format", () => {
  assert.equal(duration(250), "4m 10s");
  assert.equal(since(7200), "2h");
  assert.equal(hm(12_000), "3h 20m");
  assert.equal(hm(720), "12m");
  assert.equal(hms(3723), "1:02:03");
  assert.equal(minSec(245), "4:05");
  assert.equal(dhm(93_780), "1d 2h 3m");
  assert.equal(dhm(7380), "2h 3m");
  assert.equal(uptime(42), "42s");
  assert.equal(uptime(303), "5m 3s");
  assert.equal(uptime(11_520), "3h 12m");
  assert.equal(timeLeft(3900), "1 h 05 min");
  assert.equal(timeLeft(720), "12 min");
});

void test("UTC clocks to the minute, second or millisecond", () => {
  const at = Date.UTC(2026, 11, 4, 18, 30, 5, 250);
  assert.equal(utcClock(at), "18:30");
  assert.equal(utcClock(at, { seconds: true }), "18:30:05");
  assert.equal(utcClock(at, { millis: true }), "18:30:05.250");
});
