import { strings } from "./strings";

/** Another program holds labdeck's port on ::1, which a browser on the server may take
 *  `localhost` to be: there it would reach that program. Said on every screen. */
export function HeldNote({ port }: { port: number }) {
  return (
    <div className="banner" role="alert">
      {strings.ipv6Held(port)}
    </div>
  );
}
