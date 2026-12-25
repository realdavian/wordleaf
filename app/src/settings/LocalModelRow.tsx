import { useCore } from "../core/CoreContext";
import { useChange } from "../core/queries";
import type { LocalModelState, ModelDownload } from "../core/types";
import { Button } from "../shared/Button";
import { Problem } from "../shared/Problem";
import { bytes, timeLeft } from "../shared/words";
import { DownloadBar } from "./DownloadBar";
import { Row } from "./Row";
import styles from "./SettingsPage.module.css";

/** The model on this computer: whether it is here, and what is needed to get it here. */
export function LocalModelRow({ local }: { local: LocalModelState }) {
  const { download } = local;
  if (!download) {
    const about = local.state === "ready" ? "On this computer" : local.what;
    return <Row name={local.name} about={about} />;
  }
  return <Fetched name={local.name} download={download} />;
}

function Fetched({ name, download }: { name: string; download: ModelDownload }) {
  const core = useCore();
  const start = useChange(core.downloadLocalModel);
  const pause = useChange(core.pauseLocalModelDownload);
  const discard = useChange(core.discardLocalModelDownload);
  const { size, fetched, isRunning, problem } = download;
  const isBegun = isRunning || fetched > 0;
  const isPending = start.isPending || pause.isPending || discard.isPending;
  const failed = start.error ?? discard.error ?? (problem === null ? null : new Error(problem));
  return (
    <Row
      name={name}
      about={isBegun ? howFar(download) : `Translates on this computer · ${bytes(size)}`}
      control={
        <>
          {isBegun && (
            <DownloadBar share={fetched / size} isRunning={isRunning} label={howFar(download)} />
          )}
          <div className={styles.buttons}>
            {isRunning ? (
              <Button disabled={isPending} onClick={() => pause.mutate(undefined)}>
                Pause
              </Button>
            ) : (
              <>
                {isBegun && (
                  <Button
                    look="quietLink"
                    disabled={isPending}
                    onClick={() => discard.mutate(undefined)}
                  >
                    Remove
                  </Button>
                )}
                <Button look="main" disabled={isPending} onClick={() => start.mutate(undefined)}>
                  {isBegun ? "Continue" : "Download"}
                </Button>
              </>
            )}
          </div>
        </>
      }
    >
      {!isRunning && <Problem error={failed} />}
    </Row>
  );
}

function howFar({ size, fetched, isRunning, secondsLeft }: ModelDownload): string {
  const share = `${bytes(fetched)} of ${bytes(size)}`;
  return isRunning && secondsLeft !== null ? `${share}, ${timeLeft(secondsLeft)}` : share;
}
