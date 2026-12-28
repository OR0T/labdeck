import { Component, type ReactNode } from "react";
import { Outlet, useLocation } from "react-router-dom";
import { strings } from "./strings";

const t = strings.mishap;

interface Props {
  /** What is shown: another one is given its own chance. */
  at: string;
  /** Leaves instead of saying so in its place. */
  onFail?: () => void;
  children: ReactNode;
}

/** Keeps a mistake in one part of the page there: without this, React takes the whole page away. */
export class Mishap extends Component<Props, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError = () => ({ failed: true });

  componentDidCatch() {
    this.props.onFail?.();
  }

  componentDidUpdate(before: Props) {
    if (this.state.failed && before.at !== this.props.at) this.setState({ failed: false });
  }

  render() {
    if (!this.state.failed) return this.props.children;
    if (this.props.onFail) return null;
    return (
      <div className="mishap" role="alert">
        <h2>{t.title}</h2>
        <p>{t.text}</p>
        <div>
          <button type="button" className="btn primary" onClick={() => this.setState({ failed: false })}>
            {t.again}
          </button>
          <button type="button" className="btn" onClick={() => location.reload()}>
            {t.reload}
          </button>
        </div>
      </div>
    );
  }
}

/** Around every screen, wherever it is framed. */
export function KeptApart() {
  const { pathname, search } = useLocation();
  return (
    <Mishap at={pathname + search}>
      <Outlet />
    </Mishap>
  );
}
