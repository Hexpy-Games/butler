// Round 18: the windows on this page are the app's own UI, running outside the app. If
// one of them ever throws while it renders or in an effect, it is put up again (a few times at most) instead of
// taking its whole island down, so a visitor never meets an empty window.
import { Component, Fragment, type ReactNode } from "react";

export class Guard extends Component<{ children: ReactNode }, { tries: number; failed: boolean }> {
  state = { tries: 0, failed: false };

  static getDerivedStateFromError() { return { failed: true }; }

  componentDidCatch() { this.setState(({ tries }) => ({ tries: tries + 1, failed: false })); }

  render() {
    const { tries, failed } = this.state;
    return failed || tries > 3 ? null : <Fragment key={tries}>{this.props.children}</Fragment>;
  }
}
