import { api } from "../lib/api";
import { t } from "../lib/i18n";
import { IS_LINUX } from "../lib/platform";
import { attempt } from "../lib/ui";
import { AdmMark } from "./AdmMark";

/** Windows and macOS: Linux has no drag-out (see `start_native_drag`). */
export const CAN_DRAG_EXTENSION = !IS_LINUX;

/** The extension as a card to drag onto the browser's extensions page, which adds it there. */
export function ExtensionCard({ browser }: { browser: string }) {
  return (
    <div
      className="extcard"
      draggable
      onDragStart={(e) => {
        // The webview's own drag is cancelled; the system drags the real folder instead.
        e.preventDefault();
        void attempt(api.startExtensionDrag(), t("Could not drag the file"));
      }}
    >
      <span className="extcard__grip" aria-hidden="true" />
      <AdmMark size={38} />
      <span className="extcard__txt">
        <b>{t("Drag this card onto the {browser} page", { browser })}</b>
        <span>{t("Let go anywhere on the page.")}</span>
      </span>
    </div>
  );
}
