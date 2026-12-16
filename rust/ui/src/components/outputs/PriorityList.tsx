import { ChevronDown, ChevronUp, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import type { AudioDevice, PriorityOutput } from '@/lib/outputsApi'

function entryKeys(priority: readonly PriorityOutput[]): string[] {
  const seen = new Map<string, number>()
  return priority.map((entry) => {
    const stem = `${entry.id ?? ''}\u0000${entry.name}`
    const count = seen.get(stem) ?? 0
    seen.set(stem, count + 1)
    return `${stem}\u0000${count}`
  })
}

function connected(entry: PriorityOutput, outputs: readonly AudioDevice[]): boolean {
  const live = outputs.filter((device) => device.connected)
  if (entry.id && live.some((device) => device.id === entry.id)) return true
  const name = entry.name.toLowerCase()
  return live.filter((device) => device.name.toLowerCase() === name).length === 1
}

function inList(
  entry: PriorityOutput,
  device: AudioDevice,
  outputs: readonly AudioDevice[],
): boolean {
  if (entry.id) {
    const byId = outputs.find((output) => output.id === entry.id)
    if (byId) return byId.id === device.id
  }
  const name = entry.name.toLowerCase()
  const matches = outputs.filter((output) => output.name.toLowerCase() === name)
  return matches.length === 1 && matches[0].id === device.id
}

export function PriorityList({
  priority,
  outputs,
  onCommit,
}: {
  priority: readonly PriorityOutput[]
  outputs: readonly AudioDevice[]
  onCommit: (next: PriorityOutput[]) => Promise<boolean>
}) {
  const [announcement, setAnnouncement] = useState('')
  const buttons = useRef(new Map<string, HTMLButtonElement>())
  const pending = useRef<{ key: string; action: 'up' | 'down' } | null>(null)
  const keys = entryKeys(priority)
  const addable = outputs.filter(
    (device) =>
      device.kind === 'output' && !priority.some((entry) => inList(entry, device, outputs)),
  )

  useEffect(() => {
    const request = pending.current
    if (!request) return
    pending.current = null
    const index = entryKeys(priority).indexOf(request.key)
    if (index < 0) return
    const order = request.action === 'up' ? ['up', 'down'] : ['down', 'up']
    for (const action of order) {
      const button = buttons.current.get(`${request.key}:${action}`)
      if (button && !button.disabled) {
        button.focus()
        break
      }
    }
  }, [priority])

  const move = async (index: number, delta: -1 | 1) => {
    const target = index + delta
    if (target < 0 || target >= priority.length) return
    const next = [...priority]
    const [entry] = next.splice(index, 1)
    next.splice(target, 0, entry)
    pending.current = { key: keys[index], action: delta < 0 ? 'up' : 'down' }
    if (!(await onCommit(next))) {
      pending.current = null
      return
    }
    setAnnouncement(`${entry.name} moved to position ${target + 1} of ${next.length}.`)
  }

  const remove = async (index: number) => {
    const next = priority.filter((_, position) => position !== index)
    if (await onCommit(next)) {
      setAnnouncement(`${priority[index].name} removed from the priority list.`)
    }
  }

  const add = async (deviceId: string) => {
    const device = outputs.find((output) => output.id === deviceId)
    if (!device) return
    const next = [...priority, { name: device.name, id: device.id }]
    if (await onCommit(next)) {
      setAnnouncement(`${device.name} added to the priority list.`)
    }
  }

  return (
    <div className="mt-4" data-testid="priority-list">
      <div className="flex items-baseline justify-between gap-2">
        <h3 className="text-[13px] font-semibold">Priority order</h3>
        <span className="nf-meta">
          {priority.length === 1 ? '1 output' : `${priority.length} outputs`}
        </span>
      </div>
      {priority.length > 0 && (
        <ul aria-label="Priority outputs" className="mt-2 divide-y divide-[var(--nf-ink-line)]">
          {priority.map((entry, index) => {
            const key = keys[index]
            const isConnected = connected(entry, outputs)
            return (
              <li
                key={key}
                className="flex items-center gap-2 py-2"
                data-testid={`priority-row-${key}`}
              >
                <span className="min-w-0 flex-1 truncate text-[13px] font-medium">
                  {entry.name}
                </span>
                {!isConnected && (
                  <span className="nf-meta shrink-0" data-testid="priority-not-connected">
                    Not connected
                  </span>
                )}
                <div className="flex shrink-0 items-center gap-1">
                  <Button
                    ref={(button) => {
                      if (button) buttons.current.set(`${key}:up`, button)
                      else buttons.current.delete(`${key}:up`)
                    }}
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`Move ${entry.name} up`}
                    disabled={index === 0}
                    onClick={() => void move(index, -1)}
                  >
                    <ChevronUp className="h-4 w-4" aria-hidden="true" />
                  </Button>
                  <Button
                    ref={(button) => {
                      if (button) buttons.current.set(`${key}:down`, button)
                      else buttons.current.delete(`${key}:down`)
                    }}
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`Move ${entry.name} down`}
                    disabled={index === priority.length - 1}
                    onClick={() => void move(index, 1)}
                  >
                    <ChevronDown className="h-4 w-4" aria-hidden="true" />
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`Remove ${entry.name}`}
                    onClick={() => void remove(index)}
                  >
                    <X className="h-4 w-4" aria-hidden="true" />
                  </Button>
                </div>
              </li>
            )
          })}
        </ul>
      )}
      <label className="mt-3 flex max-w-[260px] flex-col gap-1.5 text-[12px] text-[var(--nf-color-text-secondary)]">
        Add an output
        <select
          className="nf-select"
          aria-label="Add an output"
          value=""
          disabled={addable.length === 0}
          onChange={(event) => {
            if (event.target.value) void add(event.target.value)
          }}
        >
          <option value="">Add an output</option>
          {addable.map((device) => (
            <option key={device.id} value={device.id}>
              {device.name}
            </option>
          ))}
        </select>
      </label>
      <p role="status" aria-live="polite" className="sr-only" data-testid="priority-announcement">
        {announcement}
      </p>
    </div>
  )
}
