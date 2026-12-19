import { useEffect, useId, useState, type FormEvent } from 'react'
import { CircleAlert } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { getConfig } from '@/lib/configApi'
import {
  eqOnlineFetch,
  eqOnlineSearch,
  eqOnlineSources,
  NO_SOURCE_REASON,
  type OnlineHit,
  type OnlineSource,
} from '@/lib/eqOnlineApi'

interface OnlineSearchProps {
  /** Hands the fetched file to the import sheet's preview, the same path as a file. */
  onChoose: (text: string, name: string) => Promise<void>
}

function sentence(error: unknown): string {
  const message = error instanceof Error ? error.message : String(error)
  return message.charAt(0).toUpperCase() + message.slice(1)
}

/** "Search online" part of the Import EQ sheet. Searches only allowed sources. */
export function OnlineSearch({ onChoose }: OnlineSearchProps) {
  const fieldId = useId()
  const [sources, setSources] = useState<OnlineSource[] | null>(null)
  const [enabled, setEnabled] = useState(false)
  const [sourceId, setSourceId] = useState('')
  const [query, setQuery] = useState('')
  const [hits, setHits] = useState<OnlineHit[] | null>(null)
  const [selected, setSelected] = useState<OnlineHit | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')

  useEffect(() => {
    let cancelled = false
    Promise.all([eqOnlineSources(), getConfig()]).then(
      ([list, snapshot]) => {
        if (cancelled) return
        const allowed = list.filter((source) => source.allowed)
        setSources(allowed)
        setSourceId(allowed[0]?.id ?? '')
        setEnabled(snapshot.config.eq.online_search)
      },
      (e: unknown) => {
        if (!cancelled) setError(sentence(e))
      },
    )
    return () => {
      cancelled = true
    }
  }, [])

  if (sources === null) {
    return error ? (
      <p role="alert" className="nf-note mt-4" data-tone="danger">
        <CircleAlert aria-hidden="true" />
        {error}
      </p>
    ) : (
      <p role="status" className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
        Checking online search…
      </p>
    )
  }

  const heading = (
    <h3 className="text-[14px] font-semibold" id={`${fieldId}-heading`}>
      Search online
    </h3>
  )

  if (sources.length === 0) {
    return (
      <section aria-labelledby={`${fieldId}-heading`} className="flex flex-col gap-1.5">
        {heading}
        <p
          className="text-[12.5px] text-[var(--nf-color-text-secondary)]"
          data-testid="online-reason"
        >
          {NO_SOURCE_REASON}
        </p>
        <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)]">
          File import below still works.
        </p>
      </section>
    )
  }

  if (!enabled) {
    return (
      <section aria-labelledby={`${fieldId}-heading`} className="flex flex-col gap-1.5">
        {heading}
        <p className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
          Online headphone search is off. Turn it on in Settings › Privacy.
        </p>
      </section>
    )
  }

  const search = async (event: FormEvent) => {
    event.preventDefault()
    const text = query.trim()
    if (!text) return
    setBusy(true)
    setError('')
    setSelected(null)
    try {
      setHits(await eqOnlineSearch(sourceId, text))
    } catch (e: unknown) {
      setHits(null)
      setError(sentence(e))
    } finally {
      setBusy(false)
    }
  }

  const importSelected = async () => {
    if (!selected) return
    setBusy(true)
    setError('')
    try {
      const fetched = await eqOnlineFetch(sourceId, selected.url, selected.name)
      await onChoose(fetched.text, `${fetched.name}.txt`)
    } catch (e: unknown) {
      setError(sentence(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <section aria-labelledby={`${fieldId}-heading`} className="flex flex-col gap-2.5">
      {heading}
      <form role="search" onSubmit={(event) => void search(event)} className="flex gap-2">
        <Input
          id={`${fieldId}-query`}
          aria-label="Headphone name"
          placeholder="Headphone name"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          className="flex-1"
        />
        {sources.length > 1 && (
          <Select value={sourceId} onValueChange={setSourceId}>
            <SelectTrigger aria-label="Source" className="w-[180px]">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {sources.map((source) => (
                <SelectItem key={source.id} value={source.id}>
                  {source.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
        <Button type="submit" variant="secondary" disabled={busy || !query.trim()}>
          Search
        </Button>
      </form>

      {error && (
        <p role="alert" className="nf-note" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          {error}
        </p>
      )}

      {hits && hits.length === 0 && (
        <p role="status" className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
          No headphones match “{query.trim()}”.
        </p>
      )}

      {hits && hits.length > 0 && (
        <ul
          aria-label="Search results"
          className="flex max-h-[180px] flex-col gap-1 overflow-y-auto"
        >
          {hits.map((hit) => (
            <li key={hit.url}>
              <button
                type="button"
                aria-pressed={selected?.url === hit.url}
                onClick={() => setSelected(hit)}
                className="w-full rounded-control px-3 py-1.5 text-left text-[12.5px] hover:bg-[var(--nf-ink-tint)] aria-pressed:bg-[var(--nf-ink-tint)] aria-pressed:font-semibold"
              >
                {hit.name}
              </button>
            </li>
          ))}
        </ul>
      )}

      {hits && hits.length > 0 && (
        <div className="flex items-center gap-3">
          <Button onClick={() => void importSelected()} disabled={!selected || busy}>
            Import
          </Button>
          {!selected && (
            <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)]">
              Select a headphone first.
            </p>
          )}
        </div>
      )}
    </section>
  )
}
