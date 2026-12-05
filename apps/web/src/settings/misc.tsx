// The Miscellaneous page: language, disconnect and recovery, the human behavior engine.

import type { Profile } from "../generated/Profile";
import {
  Cell,
  Checkbox,
  Choice,
  NumberField,
  Row,
  type Save,
  Section,
  section,
  sub,
} from "./fields";

export function MiscPage({ profile, save }: { profile: Profile; save: Save }) {
  const misc = profile.misc;
  const setMisc = section(save, "misc");
  const human = misc.human;
  const setHuman = sub(setMisc, "human");
  return (
    <>
      <Section title="Language">
        <Choice
          label="Backpage language"
          value={misc.backpageLanguage || null}
          options={BACKPAGE_LANGUAGES}
          none="Server default"
          name={languageName}
          onChange={(code) => setMisc({ backpageLanguage: code ?? "" })}
        />
      </Section>
      <Section title="Disconnect & recovery">
        <Checkbox
          checked={misc.disconnectAccount}
          onChange={(disconnectAccount) => setMisc({ disconnectAccount })}
        >
          Disconnect account
        </Checkbox>
        <Checkbox
          checked={misc.disconnectIfHonorLost}
          onChange={(disconnectIfHonorLost) => setMisc({ disconnectIfHonorLost })}
        >
          Disconnect if honor lost
        </Checkbox>
        <Row label="Stay disconnected after honor loss (minutes)" dim={!misc.disconnectIfHonorLost}>
          <Cell
            label="Stay disconnected after honor loss (minutes)"
            value={misc.stayDisconnectedMin}
            min={0}
            max={10000}
            step={5}
            disabled={!misc.disconnectIfHonorLost}
            onCommit={(stayDisconnectedMin) => setMisc({ stayDisconnectedMin })}
            width="w-18"
          />
        </Row>
        <Checkbox
          checked={misc.saveDeathReplay}
          onChange={(saveDeathReplay) => setMisc({ saveDeathReplay })}
          info="misc.saveDeathReplay"
        >
          Save replay on death
        </Checkbox>
        <Checkbox
          checked={misc.deathLog}
          onChange={(deathLog) => setMisc({ deathLog })}
          info="misc.deathLog"
        >
          Death log
        </Checkbox>
        <Checkbox
          checked={misc.gameLogInAccountLog}
          onChange={(gameLogInAccountLog) => setMisc({ gameLogInAccountLog })}
          info="misc.gameLogInAccountLog"
        >
          Game log in the account log
        </Checkbox>
        <Checkbox
          checked={misc.gameLogFile}
          onChange={(gameLogFile) => setMisc({ gameLogFile })}
          info="misc.gameLogFile"
        >
          Game log in its own file
        </Checkbox>
        <NumberField
          label="Reconnect after server silence (s)"
          info="misc.reconnectAfterSilenceS"
          value={misc.reconnectAfterSilenceS}
          min={0}
          max={60}
          onCommit={(reconnectAfterSilenceS) => setMisc({ reconnectAfterSilenceS })}
        />
      </Section>
      <Section title="Human behavior engine">
        <Checkbox checked={human.enabled} onChange={(enabled) => setHuman({ enabled })}>
          Enabled
        </Checkbox>
        {human.enabled && (
          <>
            <Checkbox
              checked={human.movementJitter}
              onChange={(movementJitter) => setHuman({ movementJitter })}
            >
              Movement jitter
            </Checkbox>
            <Checkbox
              checked={human.reactionDelays}
              onChange={(reactionDelays) => setHuman({ reactionDelays })}
            >
              Reaction delays
            </Checkbox>
            <Checkbox
              checked={human.microPauses}
              onChange={(microPauses) => setHuman({ microPauses })}
            >
              Micro pauses
            </Checkbox>
            <Checkbox
              checked={human.sessionFatigue}
              onChange={(sessionFatigue) => setHuman({ sessionFatigue })}
            >
              Session fatigue
            </Checkbox>
          </>
        )}
      </Section>
    </>
  );
}

/** The languages DarkOrbit's website is in, by code. */
const BACKPAGE_LANGUAGES = [
  "en",
  "de",
  "es",
  "fr",
  "it",
  "pl",
  "ru",
  "tr",
  "pt",
  "cs",
  "hu",
  "ro",
  "sv",
  "el",
  "bg",
  "sk",
];

/** A language's name in itself: `Deutsch` for `de`. */
function languageName(code: string) {
  let name = code;
  try {
    name = new Intl.DisplayNames([code], { type: "language" }).of(code) ?? code;
  } catch {
    // An unknown code: shown as is.
  }
  return name.charAt(0).toLocaleUpperCase(code) + name.slice(1);
}
