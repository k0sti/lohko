import { test, expect } from "bun:test";
import { budget, shorten, microphone } from "./kodama";
import { Circle, same } from "./circle";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";

test("one daily reservation shared across restarts", () => {
  const dir = mkdtempSync(tmpdir() + "/ledger-");
  try {
    const take = budget(dir + "/db", 2);
    expect(take()).toBe(true);
    expect(budget(dir + "/db", 2)()).toBe(true);
    expect(take()).toBe(false);
  } finally { rmSync(dir, { recursive: true }); }
});
test("200 Unicode characters, including supplementary letters", () => {
  expect(shorten("🦉".repeat(201))).toBe("🦉".repeat(200));
});
test("three answers per person, silent audio never restarts it", () => {
  const turn = new Circle();
  for (let i=0; i<3; i++) expect(turn.answer("Moi",false,"fi")).toBeTruthy();
  expect(turn.answer("",true,"fi")).toBeUndefined();
  expect(turn.answer("Moi",false,"fi")).toBeUndefined();
  expect(turn.answer("Hello",true,"en")).toContain("heard");
  expect(turn.remaining).toBe(2);
  expect(same("Hyvää vuotta!", "hyvää vuotta")).toBe(true);
  expect(same("two", "three")).toBe(false);
});

import { answer } from "./answer";
test("Kajo answers the question in its language", () => {
  expect(answer("Kuka sinä olet?", "Kajo")).toEqual({ language: "fi", text: "Olen Kajo, metsän henki." });
  expect(answer("What is your name?", "Kajo").text).toContain("I'm Kajo");
  expect(answer("Can you hear me?", "Havu").text).toContain("hear you");
});

test("the two players cannot speak over one another", () => {
  const dir = mkdtempSync(tmpdir() + "/voices-");
  try {
    const a = microphone(dir + "/db"), b = microphone(dir + "/db");
    const release = a()!;
    expect(b()).toBeUndefined();
    release();
    expect(b()).toBeFunction();
  } finally { rmSync(dir, { recursive: true }); }
});

test("Soniox language takes priority over words shared by Finnish and English", () => {
  expect(answer("What's going on?", "Kajo", "en").language).toBe("en");
  expect(answer("Hyvin menee", "Kajo", "fi").language).toBe("fi");
});
