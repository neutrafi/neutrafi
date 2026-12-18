import { useTheme } from '../../theme/ThemeProvider'
import type { RemoteViewCopy } from '../../protocol/types'
import { ViewHead, ViewMark } from './ViewParts'

export function ErrorView({ data }: { data: RemoteViewCopy }) {
  const { theme } = useTheme()
  return (
    <>
      <ViewMark glyph="!" color={theme.signal.danger} ink={theme.signal.danger} />
      <ViewHead title={data.title ?? ''} bodyText={data.body} center />
    </>
  )
}
