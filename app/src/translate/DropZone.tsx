import { Button } from "../shared/Button";
import { SheetPicture } from "../shared/SheetPicture";
import { PixelIcon } from "../shared/PixelIcon";
import styles from "./DropZone.module.css";

const IS_MAC = navigator.userAgent.includes("Mac");
const LINES = [34, 480, 310, 30, 520, 260];
const BEFORE = LINES.map(() => "waiting" as const);
const AFTER = LINES.map(() => "done" as const);

type Props = { isOver: boolean; isLooking: boolean; onChoose: () => void };

export function DropZone({ isOver, isLooking, onChoose }: Props) {
  return (
    <div className={`${styles.zone} ${isOver ? styles.over : ""}`} aria-busy={isLooking}>
      <div className={styles.picture} aria-hidden="true">
        <SheetPicture texts={LINES} states={BEFORE} />
        <PixelIcon name="arrow" size={20} />
        <SheetPicture texts={LINES} states={AFTER} />
      </div>
      <p className={styles.title}>{isLooking ? "Looking at it…" : "Drop a document here"}</p>
      <p className={styles.or}>
        or
        <Button look="link" title={IS_MAC ? "⌘O" : "Ctrl+O"} onClick={onChoose}>
          choose a file
        </Button>
      </p>
      <p className="small">PDF · Word · PowerPoint · Markdown</p>
    </div>
  );
}
