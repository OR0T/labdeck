import { Link } from "react-router-dom";
import { useWide } from "../shell/useWide";
import { strings } from "../strings";

export default function Today() {
  // On wide screens the sidebar already has the settings link.
  const wide = useWide();
  return (
    <div className="page">
      <header className="page-head">
        <h1>{strings.today.title}</h1>
        {!wide && (
          <Link className="btn" to="/settings">
            {strings.nav.settings}
          </Link>
        )}
      </header>
    </div>
  );
}
