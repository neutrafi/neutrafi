import { act } from 'react'
import { createRoot, type Root, type TestNode } from 'test-renderer'

import { themes } from '../../theme/tokens'
import type {
  PositionUpdate,
  RemoteAction,
  RemoteActionId,
  RemoteView,
  RemoteViewDataMap,
  RemoteViewId,
} from '../../protocol/types'
import { RemoteSurveyView } from '../RemoteSurveyScreen'

// React act() wants to know it runs in a test environment.
;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

interface Tree {
  texts: string[]
  labels: string[]
  adjustables: string[]
}

function flatten(node: TestNode, out: Tree): void {
  if (typeof node === 'string') {
    out.texts.push(node)
    return
  }
  const label = node.props.accessibilityLabel
  if (typeof label === 'string') out.labels.push(label)
  if (node.props.accessibilityRole === 'adjustable' && typeof label === 'string') {
    out.adjustables.push(label)
  }
  for (const child of node.children) flatten(child, out)
}

function renderView(view: RemoteView, position?: PositionUpdate, captureProgress?: number) {
  const root: Root = createRoot()
  const sent: RemoteAction[] = []
  act(() => {
    root.render(
      <RemoteSurveyView
        view={view}
        position={position ?? null}
        onAction={(action) => {
          sent.push(action)
        }}
        recording={captureProgress !== undefined}
        captureProgress={captureProgress}
      />,
    )
  })
  const tree: Tree = { texts: [], labels: [], adjustables: [] }
  for (const child of root.container.children) flatten(child, tree)
  const press = (label: string) => {
    const target = root.container.queryAll((node) => node.props.accessibilityLabel === label, {
      includeSelf: true,
    })
    expect(target.length).toBeGreaterThan(0)
    // `onPress` lives on the Pressable fiber, not the host props.
    let fiber = target[0].unstable_fiber
    while (fiber) {
      const props = fiber.memoizedProps as { onPress?: () => void } | undefined
      if (props && typeof props.onPress === 'function') {
        act(() => {
          props.onPress?.()
        })
        return
      }
      fiber = fiber.return as typeof fiber
    }
    throw new Error(`no onPress handler found for ${label}`)
  }
  const adjust = (label: string, actionName: 'increment' | 'decrement') => {
    const target = root.container.queryAll((node) => node.props.accessibilityLabel === label, {
      includeSelf: true,
    })
    expect(target.length).toBeGreaterThan(0)
    let fiber = target[0].unstable_fiber
    while (fiber) {
      const props = fiber.memoizedProps as
        | { onAccessibilityAction?: (event: { nativeEvent: { actionName: string } }) => void }
        | undefined
      if (props && typeof props.onAccessibilityAction === 'function') {
        act(() => {
          props.onAccessibilityAction?.({ nativeEvent: { actionName } })
        })
        return
      }
      fiber = fiber.return as typeof fiber
    }
    throw new Error(`no onAccessibilityAction handler found for ${label}`)
  }
  /** Calls a touch handler of the slider with this label, at `x` on a 120 pt track. */
  const slide = (label: string, name: string, x = 0) => {
    const slider = root.container.queryAll((node) => node.props.accessibilityLabel === label)[0]
    const nativeEvent = { locationX: x, layout: { width: 120 } }
    act(() => (slider.props[name] as (event: unknown) => void)({ nativeEvent }))
  }
  const dotColor = (testID: string): string | undefined => {
    const target = root.container.queryAll((node) => node.props.testID === testID, {
      includeSelf: true,
    })
    expect(target.length).toBeGreaterThan(0)
    const style = target[0].props.style as Record<string, unknown> | undefined
    return typeof style?.backgroundColor === 'string' ? style.backgroundColor : undefined
  }
  return { ...tree, sent, press, adjust, slide, dotColor }
}

function viewOf<V extends RemoteViewId>(
  view: V,
  data: RemoteViewDataMap[V],
  actions: RemoteActionId[] = [],
  revision = 4,
): RemoteView {
  return { surveyId: 'srv_1', revision, view, actions, data } as RemoteView
}

const dot: PositionUpdate = {
  surveyId: 'srv_1',
  xM: 3.08,
  yM: 2.66,
  uncertaintyM: 0.08,
  tracking: 'ok',
  still: false,
}

describe('remote survey screens', () => {
  test('setup_confirm draws the rows and Confirm', () => {
    const screen = renderView(
      viewOf(
        'setup_confirm',
        {
          title: 'Confirm your setup',
          body: 'Found automatically.',
          rows: [
            { label: 'Microphone', value: 'iPhone 15 Pro' },
            { label: 'Mic calibration', value: 'Approved model · built-in compensation' },
            { label: 'Output', value: 'Audient iD14' },
            { label: 'Channels', value: 'Left and right' },
            { label: 'Timing', value: 'Automatic (acoustic)', warn: true },
          ],
        },
        ['confirm_setup'],
      ),
    )
    expect(screen.texts).toContain('Calibrate')
    expect(screen.texts).toContain('Confirm your setup')
    expect(screen.texts).toContain('Found automatically.')
    expect(screen.texts).toContain('iPhone 15 Pro')
    expect(screen.texts).toContain('Audient iD14')
    expect(screen.labels).toContain('Confirm')
  })

  test('speakers draws per-side state, spacing and Retry', () => {
    const screen = renderView(
      viewOf(
        'speakers',
        {
          title: 'Find your speakers',
          body: 'Now hold the phone 2–3 cm from the right speaker.',
          speakers: [
            { side: 'left', state: 'found' },
            { side: 'right', state: 'listening' },
          ],
          spacingM: 2,
        },
        ['retry'],
      ),
    )
    expect(screen.texts).toContain('Find your speakers')
    expect(screen.texts).toContain('Found')
    expect(screen.texts).toContain('Listening…')
    expect(screen.texts).toContain('Speakers are 2.00 m apart')
    expect(screen.labels).toContain('Retry')
    expect(screen.labels).toContain('Speaker illustration, asking about the right speaker')
  })

  test('levels draws the prompt, the meter and Test level', () => {
    const screen = renderView(
      viewOf(
        'levels',
        {
          title: 'Set your levels',
          prompt: 'Turn the speakers up a little',
          body: 'The test was too quiet to measure the bass.',
          meter: { levelDb: -38, tone: 'warn' },
        },
        ['retry'],
      ),
    )
    expect(screen.texts).toContain('Turn the speakers up a little')
    expect(screen.texts).toContain('The test was too quiet to measure the bass.')
    expect(screen.texts).toContain('−38 dBFS')
    expect(screen.labels).toContain('Test level')
    expect(screen.labels).not.toContain('Retry')
  })

  test('a check that failed says why and can be repeated or left out', () => {
    const body = 'The sweep was too quiet to trust. The filter is saved and on.'
    const screen = renderView(
      viewOf('apply', { title: 'Apply', body, status: 'verifying' }, ['retry', 'skip']),
    )
    expect(screen.texts).toContain(body)
    expect(screen.labels).toContain('Retry')
    expect(screen.labels).toContain('Finish without the check')
    expect(screen.labels).not.toContain('Skip spot')
  })

  test('a good level offers Continue before another test', () => {
    const screen = renderView(
      viewOf(
        'levels',
        {
          title: 'Set your levels',
          prompt: 'Your level is good for measuring.',
          meter: { levelDb: -18, tone: 'good' },
        },
        ['retry', 'continue'],
      ),
    )
    const labels = screen.labels.filter((label) => /Continue|Test level/.test(label ?? ''))
    expect(labels).toEqual(['Continue', 'Test level'])
  })

  test('area draws the two choices and tapping one sends choose_area', () => {
    const screen = renderView(
      viewOf(
        'area',
        {
          title: 'Where do you listen?',
          body: 'Either way, the first spot is your seat.',
          choices: [
            {
              area: 'seat',
              label: 'Just my seat',
              description: 'Best for one listener. Spots stay within about 40 cm of your head.',
            },
            {
              area: 'sofa',
              label: 'Whole sofa',
              description: 'Best when several people listen. Spots spread across the sofa.',
            },
          ],
          selected: 'seat',
        },
        ['choose_area'],
      ),
    )
    expect(screen.texts).toContain('Just my seat')
    expect(screen.texts).toContain('Whole sofa')
    screen.press('Whole sofa')
    expect(screen.sent).toEqual([
      { surveyId: 'srv_1', revision: 4, action: 'choose_area', value: { area: 'sofa' } },
    ])
  })

  test('measure shows how far the recording is while the phone records', () => {
    const view = viewOf(
      'measure',
      { title: 'Measure', status: 'Hold still…', spots: { captured: 2, max: 15 }, rings: [] },
      [],
    )
    expect(renderView(view, undefined, 42).texts).toContain('Recording · 42 %')
    expect(renderView(view).texts.some((text) => text.startsWith('Recording'))).toBe(false)
  })

  test('measure uses the warning colour for the status dot in the retry state', () => {
    const data = {
      title: 'Measure',
      body: 'You moved again. Try once more, or skip this spot.',
      status: 'Spot 6 did not measure cleanly',
      spots: { captured: 5, max: 15 },
      rings: [],
    }
    const normal = renderView(viewOf('measure', data, ['skip']), dot)
    const retry = renderView(viewOf('measure', data, ['retry', 'skip']), dot)
    expect(normal.dotColor('measure-status-dot')).not.toBe(retry.dotColor('measure-status-dot'))
    expect([themes.light.signal.warning, themes.dark.signal.warning]).toContain(
      retry.dotColor('measure-status-dot'),
    )
  })

  test('measure draws the map, status, spots counter and the offered buttons', () => {
    const screen = renderView(
      viewOf(
        'measure',
        {
          title: 'Measure',
          body: 'Move to a glowing ring. Hold still inside it to measure.',
          status: 'Results settling: 0.4 dB change',
          spots: { captured: 5, min: 3, max: 15 },
          settled: false,
          rings: [
            { xM: 3.0, yM: 2.9, radiusM: 0.13, state: 'done' },
            { xM: 3.0, yM: 2.55, radiusM: 0.13, state: 'next' },
            { xM: 3.0, yM: 3.25, radiusM: 0.13, state: 'todo' },
          ],
        },
        ['skip', 'stop_here'],
      ),
      dot,
    )
    expect(screen.texts).toContain('Move to a glowing ring. Hold still inside it to measure.')
    expect(screen.texts).toContain('Results settling: 0.4 dB change')
    expect(screen.texts).toContain('5 of up to 15 spots')
    expect(screen.labels).toContain('Skip spot')
    expect(screen.labels).toContain('Stop here')
    expect(screen.labels).not.toContain('Retry')
    expect(screen.labels).not.toContain('Capture')
    screen.press('Stop here')
    expect(screen.sent).toEqual([{ surveyId: 'srv_1', revision: 4, action: 'stop_here' }])
  })

  test('results draws the lines and Remove per spot, Left out for excluded', () => {
    const screen = renderView(
      viewOf(
        'results',
        {
          title: 'Results',
          body: 'Open Neutrafi on your desktop for the graphs.',
          lines: ['7 spots measured', 'Room modes at 42, 68 and 118 Hz', 'RT60 0.38 s'],
          spots: [
            { pointId: 'pt_1', label: 'Spot 1 · seat', excluded: false },
            { pointId: 'pt_2', label: 'Spot 2', excluded: false },
            { pointId: 'pt_4', label: 'Spot 4', excluded: true },
          ],
        },
        ['remove_spot'],
      ),
    )
    expect(screen.texts).toContain('7 spots measured')
    expect(screen.texts).toContain('Spot 1 · seat')
    expect(screen.texts).toContain('Left out')
    expect(screen.labels).toContain('Remove Spot 1 · seat')
    expect(screen.labels).toContain('Remove Spot 2')
    expect(screen.labels).not.toContain('Remove Spot 4')
    screen.press('Remove Spot 2')
    expect(screen.sent).toEqual([
      { surveyId: 'srv_1', revision: 4, action: 'remove_spot', value: { pointId: 'pt_2' } },
    ])
  })

  test('target draws the cards, fine-tune steppers and add-on toggles', () => {
    const screen = renderView(
      viewOf(
        'target',
        {
          title: 'Choose your target',
          cards: [
            {
              id: 'living_room_warm',
              name: 'Living-room warm',
              description: 'A gentle tilt for relaxed listening.',
              selected: true,
            },
            {
              id: 'natural_slope',
              name: 'Natural slope',
              description: 'Close to the measured in-room target.',
              selected: false,
            },
          ],
          fineTune: { bassDb: 1, trebleDb: 0 },
          addons: { night: true, dialogue: false },
          saved: [
            { id: 'saved:0', name: 'Movie night', selected: false },
            { id: 'saved:1', name: 'Late evening', selected: false },
          ],
        },
        ['pick_target', 'fine_tune', 'set_addon'],
      ),
    )
    expect(screen.texts).toContain('Living-room warm')
    expect(screen.texts).toContain('Saved targets')
    screen.press('Late evening')
    expect(screen.sent).toContainEqual({
      surveyId: 'srv_1',
      revision: 4,
      action: 'pick_target',
      value: { targetId: 'saved:1' },
    })
    expect(screen.texts).toContain('+1.0 dB')
    expect(screen.texts).toContain('0.0 dB')
    expect(screen.texts).toContain('Night')
    expect(screen.texts).toContain('Dialogue')
    expect(screen.adjustables).toEqual(['Bass', 'Treble'])
    screen.adjust('Bass', 'increment')
    expect(screen.sent).toContainEqual({
      surveyId: 'srv_1',
      revision: 4,
      action: 'fine_tune',
      value: { bassDb: 1.5, trebleDb: 0 },
    })
    screen.adjust('Treble', 'decrement')
    expect(screen.sent).toContainEqual({
      surveyId: 'srv_1',
      revision: 4,
      action: 'fine_tune',
      value: { bassDb: 1, trebleDb: -0.5 },
    })
    screen.press('Dialogue')
    expect(screen.sent).toContainEqual({
      surveyId: 'srv_1',
      revision: 4,
      action: 'set_addon',
      value: { addon: 'dialogue', enabled: true },
    })
    screen.press('Natural slope')
    expect(screen.sent).toContainEqual({
      surveyId: 'srv_1',
      revision: 4,
      action: 'pick_target',
      value: { targetId: 'natural_slope' },
    })
  })

  test('a scroll that starts on a slider sends no target', () => {
    const data = { title: 'Choose your target', cards: [], fineTune: { bassDb: 1, trebleDb: 0 } }
    const screen = renderView(viewOf('target', data, ['fine_tune']))
    screen.slide('Bass', 'onLayout')
    screen.slide('Bass', 'onResponderGrant', 110)
    screen.slide('Bass', 'onResponderTerminate')
    expect(screen.sent).toEqual([])
    expect(screen.adjustables).toEqual(['Bass', 'Treble'])

    screen.slide('Bass', 'onResponderGrant', 110)
    screen.slide('Bass', 'onResponderRelease')
    expect(screen.sent.map((action) => action.value)).toEqual([{ bassDb: 5, trebleDb: 0 }])
  })

  test('strength draws the choices and the range note when sent', () => {
    const screen = renderView(
      viewOf(
        'strength',
        {
          title: 'Correction strength',
          choices: [
            {
              strength: 'gentle',
              label: 'Gentle',
              description: 'Light correction for a soft touch.',
            },
            {
              strength: 'normal',
              label: 'Normal',
              description: 'The usual correction for this room.',
            },
            {
              strength: 'strong',
              label: 'Strong',
              description: 'Maximum correction for a dull room.',
            },
          ],
          selected: 'normal',
          rangeNote: 'This phone is not in the comparison list.',
        },
        ['set_strength', 'continue'],
      ),
    )
    expect(screen.texts).toContain('Gentle')
    expect(screen.texts).toContain('Strong')
    expect(screen.texts).toContain('This phone is not in the comparison list.')
    screen.press('Strong')
    screen.press('Continue')
    expect(screen.sent).toEqual([
      { surveyId: 'srv_1', revision: 4, action: 'set_strength', value: { strength: 'strong' } },
      { surveyId: 'srv_1', revision: 4, action: 'continue' },
    ])
  })

  test('listen draws the A/B toggle and Apply', () => {
    const screen = renderView(
      viewOf(
        'listen',
        {
          title: 'Listen',
          body: 'Levels matched (−1.8 dB)',
          side: 'b',
          labels: { a: 'Before', b: 'After' },
        },
        ['ab_select', 'apply'],
      ),
    )
    expect(screen.texts).toContain('Levels matched (−1.8 dB)')
    expect(screen.texts).toContain('Before')
    expect(screen.texts).toContain('After')
    expect(screen.labels).toContain('Apply')
    expect(screen.labels).not.toContain('I prefer X')
    screen.press('Before')
    expect(screen.sent).toEqual([
      { surveyId: 'srv_1', revision: 4, action: 'ab_select', value: { side: 'a' } },
    ])
  })

  test('listen with a blind trial draws the round count and the answers', () => {
    const screen = renderView(
      viewOf(
        'listen',
        {
          title: 'Blind test',
          body: 'Which do you prefer?',
          side: 'a',
          labels: { a: 'X', b: 'Y' },
          blind: { trialId: 'trial_2', trial: 2, trials: 5 },
        },
        ['ab_select', 'blind_answer'],
      ),
    )
    expect(screen.texts).toContain('Round 2 of 5')
    expect(screen.labels).toContain('I prefer X')
    expect(screen.labels).toContain('I prefer Y')
    screen.press('I prefer Y')
    expect(screen.sent).toContainEqual({
      surveyId: 'srv_1',
      revision: 4,
      action: 'blind_answer',
      value: { trialId: 'trial_2', answer: 'y' },
    })
  })

  test('apply draws the status steps and no buttons while it runs', () => {
    const screen = renderView(
      viewOf('apply', {
        title: 'Apply',
        body: 'Hold the phone at your main seat. One sweep plays through the new filter.',
        status: 'verifying',
      }),
    )
    expect(screen.texts).toContain('Saving')
    expect(screen.texts).toContain('Activating')
    expect(screen.texts).toContain('Verifying at the seat')
    expect(screen.labels).toEqual([])
  })

  test('apply with status worse offers Keep previous filter and Use new filter', () => {
    const screen = renderView(
      viewOf(
        'apply',
        {
          title: 'The new filter measured worse',
          body: 'At your seat it is 1.2 dB further from the target than your previous filter.',
          status: 'worse',
        },
        ['keep_previous', 'apply'],
      ),
    )
    expect(screen.texts).toContain('Fail')
    expect(screen.labels).toContain('Keep previous filter')
    expect(screen.labels).toContain('Use new filter')
    expect(screen.labels).not.toContain('Apply')
    screen.press('Keep previous filter')
    expect(screen.sent).toEqual([{ surveyId: 'srv_1', revision: 4, action: 'keep_previous' }])
  })

  test('done draws the closing copy and no buttons', () => {
    const screen = renderView(
      viewOf('done', {
        title: 'All set',
        body: 'Room correction is on for Studio room. Next reminder in 3 months.',
      }),
    )
    expect(screen.texts).toContain('All set')
    expect(screen.texts).toContain(
      'Room correction is on for Studio room. Next reminder in 3 months.',
    )
    expect(screen.labels).toEqual([])
  })

  test('error draws the desktop message and no buttons', () => {
    const screen = renderView(
      viewOf('error', {
        title: 'Measuring paused',
        body: 'Audient iD14 disconnected. Reconnect it to go on. Measured spots are saved.',
      }),
    )
    expect(screen.texts).toContain('Measuring paused')
    expect(screen.texts).toContain(
      'Audient iD14 disconnected. Reconnect it to go on. Measured spots are saved.',
    )
    expect(screen.labels).toEqual([])
  })

  test('a view with no actions still offers Leave survey, and a notice shows above it', () => {
    const root: Root = createRoot()
    const left = jest.fn()
    const cleared = jest.fn()
    act(() => {
      root.render(
        <RemoteSurveyView
          view={viewOf('done', { title: 'Finished', body: 'All spots are saved.' })}
          position={null}
          onAction={() => undefined}
          notice="Microphone access is off."
          onClearNotice={cleared}
          micBlocked
          onLeave={left}
        />,
      )
    })
    const tree: Tree = { texts: [], labels: [], adjustables: [] }
    for (const child of root.container.children) flatten(child, tree)
    expect(tree.texts.some((text) => text.includes('Microphone access is off.'))).toBe(true)
    expect(tree.labels).toContain('Open Settings')
    expect(tree.labels.some((label) => label.startsWith('Microphone access is off.'))).toBe(true)
    const leave = root.container.queryAll(
      (node) => node.props.accessibilityLabel === 'Leave survey',
      {
        includeSelf: true,
      },
    )
    expect(leave.length).toBeGreaterThan(0)
    let fiber = leave[0].unstable_fiber
    while (fiber && typeof (fiber.memoizedProps as { onPress?: unknown })?.onPress !== 'function') {
      fiber = fiber.return as typeof fiber
    }
    act(() => {
      ;(fiber!.memoizedProps as { onPress: () => void }).onPress()
    })
    expect(left).toHaveBeenCalledTimes(1)
    expect(cleared).not.toHaveBeenCalled()
    act(() => root.unmount())
  })
})
