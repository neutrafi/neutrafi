import { spawnSync } from 'child_process'
import { mkdtempSync, rmSync } from 'fs'
import { tmpdir } from 'os'
import { join } from 'path'

const MODULE = join(__dirname, '../../../modules/neutrafi-pinned-ws')

// The iPhone's sample counter is Swift, so only a Mac can run it.
const onMac = process.platform === 'darwin' ? test : test.skip

onMac(
  'the iPhone recording ends at the exact number of samples',
  () => {
    const folder = mkdtempSync(join(tmpdir(), 'nf-capture-'))
    try {
      const program = join(folder, 'check')
      const files = ['ios/CaptureBuffer.swift', 'tests/CaptureBufferCheck.swift']
      const build = spawnSync(
        'swiftc',
        ['-parse-as-library', ...files.map((file) => join(MODULE, file)), '-o', program],
        { encoding: 'utf8' },
      )
      expect(build.stderr).toBe('')
      const run = spawnSync(program, { encoding: 'utf8' })
      expect({ out: run.stdout, error: run.stderr }).toEqual({ out: 'ok\n', error: '' })
    } finally {
      rmSync(folder, { recursive: true, force: true })
    }
  },
  120_000,
)
