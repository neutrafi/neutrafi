import { useEffect, useState } from 'react'
import { Switch } from '@/components/ui/switch'
import { getConfig, setConfigSection, subscribeConfigChanges } from '@/lib/configApi'
import { eqOnlineSources, NO_SOURCE_REASON, type OnlineSource } from '@/lib/eqOnlineApi'
import { Row, messageOf } from './SettingsParts'

/** Settings › Privacy: the opt-in switch for online headphone search. */
export function OnlineSearchRow() {
  const [sources, setSources] = useState<OnlineSource[] | null>(null)
  const [enabled, setEnabled] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    Promise.all([eqOnlineSources(), getConfig()]).then(
      ([list, snapshot]) => {
        setSources(list)
        setEnabled(snapshot.config.eq.online_search)
      },
      (e: unknown) => setError(messageOf(e)),
    )
  }, [])

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | null = null
    void subscribeConfigChanges((snapshot) => {
      if (!cancelled) setEnabled(snapshot.config.eq.online_search)
    }).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])

  const allowed = sources?.some((source) => source.allowed) ?? false

  const toggle = async (checked: boolean) => {
    setBusy(true)
    try {
      const snapshot = await setConfigSection('eq', { online_search: checked })
      setEnabled(snapshot.config.eq.online_search)
      setError(null)
    } catch (e: unknown) {
      setError(messageOf(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Row
      label="Online headphone search"
      action={
        <Switch
          aria-label="Search for headphone EQ files online"
          aria-describedby={allowed ? undefined : 'online-search-reason'}
          checked={allowed && enabled}
          disabled={!allowed || busy || sources === null}
          onCheckedChange={(checked) => void toggle(checked)}
          data-testid="online-search-switch"
        />
      }
    >
      {allowed ? (
        'Off by default. When on, Import EQ can search the sources that have given permission. Searching sends a request to each source.'
      ) : sources === null ? (
        'Checking…'
      ) : (
        <span id="online-search-reason">{NO_SOURCE_REASON}</span>
      )}
      {error && (
        <span role="alert" className="block text-[var(--nf-color-feedback-danger)]">
          {error}
        </span>
      )}
    </Row>
  )
}
