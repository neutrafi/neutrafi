/**
 * Share the phone event log as a plain `.txt` through the system share sheet.
 * The copy goes to the cache folder, which the system may clear at any time.
 */
import { File, Paths } from 'expo-file-system'
import * as Sharing from 'expo-sharing'

import { readEventLog } from './eventLog'

const SHARE_FILE_NAME = 'neutrafi-phone-log.txt'

/** Resolves `empty` when there is nothing to share yet. */
export async function shareEventLog(): Promise<'shared' | 'empty'> {
  const text = await readEventLog()
  if (!text) return 'empty'
  if (!(await Sharing.isAvailableAsync())) {
    throw new Error('Sharing is not available on this phone.')
  }
  const file = new File(Paths.cache, SHARE_FILE_NAME)
  if (file.exists) file.delete()
  file.create()
  await file.write(text)
  await Sharing.shareAsync(file.uri, {
    mimeType: 'text/plain',
    UTI: 'public.plain-text',
    dialogTitle: 'Share Neutrafi phone log',
  })
  return 'shared'
}
