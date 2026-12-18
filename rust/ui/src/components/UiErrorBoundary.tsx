import { Component, type ErrorInfo, type ReactNode } from 'react'
import { Button } from '@/components/ui/button'
import { describeError, reportUiError } from '@/lib/uiErrors'
import { EmptyState } from './EmptyState'

interface UiErrorBoundaryProps {
  children: ReactNode
}

interface UiErrorBoundaryState {
  failed: boolean
}

/**
 * Last-resort screen for one window. It logs the error and offers Reload, so
 * a crash in one page does not leave a blank window.
 */
export class UiErrorBoundary extends Component<UiErrorBoundaryProps, UiErrorBoundaryState> {
  state: UiErrorBoundaryState = { failed: false }

  static getDerivedStateFromError(): UiErrorBoundaryState {
    return { failed: true }
  }

  componentDidCatch(error: unknown, info: ErrorInfo): void {
    reportUiError({
      kind: 'boundary',
      message: describeError(error),
      stack: error instanceof Error ? error.stack : undefined,
      source: info.componentStack ?? undefined,
    })
  }

  render(): ReactNode {
    if (!this.state.failed) return this.props.children
    return (
      <div role="alert" className="flex min-h-screen items-center justify-center p-6">
        <EmptyState
          title="Neutrafi hit a problem"
          body="Reload to keep going. The error was written to the log."
          action={<Button onClick={() => window.location.reload()}>Reload</Button>}
        />
      </div>
    )
  }
}
