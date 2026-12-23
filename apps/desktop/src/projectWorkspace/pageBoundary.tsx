import { Component, type ReactNode } from 'react'

/** A screen that throws says so in its own space; the sidebar and Back keep working. */
export class PageBoundary extends Component<{ children: ReactNode; onLeave: () => void; /** A change of page clears the message without remounting what works. */ resetKey?: string }, { failed: boolean }> {
  state = { failed: false }

  static getDerivedStateFromError() {
    return { failed: true }
  }

  componentDidUpdate(previous: { resetKey?: string }) {
    if (this.state.failed && previous.resetKey !== this.props.resetKey) this.setState({ failed: false })
  }

  render() {
    if (!this.state.failed) return this.props.children
    return <div role="alert" className="empty-state pw-empty"><h2>This screen could not be shown</h2><p>Your files and names are unaffected. Go back, or try the screen again.</p><button className="primary" onClick={() => { this.setState({ failed: false }); this.props.onLeave() }}>Go to Processed</button> <button onClick={() => this.setState({ failed: false })}>Try again</button></div>
  }
}
