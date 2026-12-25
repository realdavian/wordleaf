import { Component, type ReactNode } from "react";

import { Button } from "./Button";
import styles from "./ErrorBoundary.module.css";

type Props = { children: ReactNode };
type State = { hasFailed: boolean };

/** Keeps a fault in one page from emptying the whole window. */
export class ErrorBoundary extends Component<Props, State> {
  override state: State = { hasFailed: false };

  static getDerivedStateFromError(): State {
    return { hasFailed: true };
  }

  override render() {
    if (!this.state.hasFailed) return this.props.children;
    return (
      <main className={styles.page}>
        <h1>This page could not be shown.</h1>
        <p>Your translations are not affected. They are saved as they are made.</p>
        <Button onClick={() => this.setState({ hasFailed: false })}>Try again</Button>
      </main>
    );
  }
}
