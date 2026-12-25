import { useCore } from "../core/CoreContext";
import { Button } from "../shared/Button";
import { useToldChange } from "../shared/useToldChange";
import { Row } from "./Row";

const NAME = "Licences";

/** Those of the app and of everything that it is made with. */
export function Licences() {
  const core = useCore();
  const show = useToldChange(core.openLicences);
  return (
    <Row
      name={NAME}
      control={
        <Button
          aria-label="Show the licences"
          disabled={show.isPending}
          onClick={() => show.mutate()}
        >
          Show
        </Button>
      }
    />
  );
}
