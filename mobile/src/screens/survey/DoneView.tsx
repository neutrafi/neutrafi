import { useTheme } from '../../theme/ThemeProvider'
import type { RemoteViewCopy } from '../../protocol/types'
import { ViewHead, ViewMark } from './ViewParts'

export function DoneView({ data }: { data: RemoteViewCopy }) {
  const { theme } = useTheme()
  return (
    <>
      <ViewMark glyph="✓" color={theme.signal.live} ink={theme.signal.live} />
      <ViewHead title={data.title ?? ''} bodyText={data.body} center />
    </>
  )
}
