import { useState, type FormEvent } from 'react'
import {
  AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent, AlertDialogDescription,
  AlertDialogFooter, AlertDialogHeader, AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { Field, FieldDescription, FieldGroup, FieldLabel, FieldLegend, FieldSet } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from '@/components/ui/sheet'
import { api, type EditParams } from '@/lib/api'
import { pickOr } from '@/lib/pick'
import type { Result, Snapshot } from '@/lib/snapshot'
import { strings } from '@/lib/strings'
import { Caps, SECTION_TITLE } from './Marks'

const t = strings.edit
// The column is 320 px: the sheet takes it whole; compact controls in the panel's 11 px type
const INPUT = 'h-6 px-1.5 font-mono text-[11px] md:text-[11px]'
const LEGEND = `mb-1 ${SECTION_TITLE}`

// Registry edits from the panel (spec §8, §7.8): a service's title and port, deleting a service or a project,
// opening and releasing an activity — the five operations of POST /api/edit/<op>. There is no field for a command,
// folder or environment: the API refuses them, and they are edited in the file or with the CLI.
// The daemon re-reads the file before it answers, so the next snapshot already shows the change
export function EditSheet({ open, onOpenChange, snap, initialKey, disabled }: {
  open: boolean
  onOpenChange: (open: boolean) => void
  snap: Snapshot
  /** The selected service: the sheet opens on it and its project. */
  initialKey?: string
  disabled: boolean
}) {
  const projects = snap.projects.map((p) => ({ id: p.id, title: snap.services.find((s) => s.project === p.id)?.projectTitle ?? p.id }))
  const initial = snap.services.find((s) => s.key === initialKey)
  const [chosen, setProject] = useState(initial?.project ?? projects[0]?.id)
  const [key, setKey] = useState(initial?.key)
  const [seen, setSeen] = useState({ open, initialKey })
  // Each opening starts from the selected service (adjusted during render, not in an effect: no stale frame)
  if (open !== seen.open || initialKey !== seen.initialKey) {
    setSeen({ open, initialKey })
    if (open) {
      setProject(initial?.project ?? projects[0]?.id)
      setKey(initial?.key)
    }
  }
  // A choice that disappeared (a project just deleted here, or from the file) falls back to one that exists
  const project = pickOr(projects, (p) => p.id === chosen)?.id
  const services = snap.services.filter((s) => s.project === project)
  const service = pickOr(services, (s) => s.key === key)
  const activities = snap.activities.filter((a) => a.project === project)

  const [result, setResult] = useState<Result>()
  const [busy, setBusy] = useState(false)
  const run = async <K extends keyof EditParams>(op: K, params: EditParams[K]) => {
    setBusy(true)
    setResult(undefined)
    const r = await api.edit(op, params)
    setBusy(false)
    setResult(r)
    return r.ok
  }
  // Every change that cannot be undone from the panel asks first: deleting a service or a project, releasing an activity
  const [confirm, setConfirm] = useState<{ title: string; text: string; action: string; run: () => void }>()
  const ask = (title: string, run: () => void, text: string = t.confirmDeleteText, action: string = t.confirmDelete) => setConfirm({ title, text, action, run })
  const off = disabled || busy

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent side="right" className="gap-0 overflow-y-auto font-sans text-[11px] data-[side=right]:w-full">
        <SheetHeader className="p-3 pr-10">
          <SheetTitle className="font-bold"><Caps className="text-[12px]">{t.title}</Caps></SheetTitle>
          <SheetDescription className="text-[11px]">{t.description}</SheetDescription>
        </SheetHeader>
        <div className="flex flex-col gap-4 px-3 pb-3">
          <Field className="gap-1">
            <FieldLabel htmlFor="edit-project">{t.project}</FieldLabel>
            <Select value={project} onValueChange={(v) => (setProject(v), setKey(undefined), setResult(undefined))}>
              <SelectTrigger id="edit-project" className={`w-full ${INPUT}`}><SelectValue /></SelectTrigger>
              <SelectContent>
                {projects.map((p) => <SelectItem key={p.id} value={p.id} className="text-[11px]">{p.title}</SelectItem>)}
              </SelectContent>
            </Select>
          </Field>

          {service && (
            <ServiceForm
              key={`${service.key}:${service.title}:${service.port}`}
              services={services}
              current={service}
              disabled={off}
              onPick={(k) => (setKey(k), setResult(undefined))}
              onSave={(params) => run('service', params)}
              onDelete={() => ask(t.confirmDeleteService(service.key), () => void run('delete-service', { key: service.key }))}
            />
          )}

          <FieldSet className="gap-1">
            <FieldLegend data-section-title className={LEGEND}><Caps>{t.activities}</Caps></FieldLegend>
            {activities.length === 0 && <p className="text-muted-foreground">{t.noActivities}</p>}
            {activities.map((a) => (
              <div key={a.id} data-activity={a.id} className="flex items-center gap-2">
                <span className="min-w-0 flex-1 truncate">{a.title}</span>
                <span className="font-mono text-[10px] text-muted-foreground tabular-nums">{a.opened}</span>
                <Button type="button" size="xs" variant="outline" aria-label={t.release(a.title)} disabled={off} onClick={() => ask(t.confirmRelease(a.title), () => void run('release', { project: project!, activity: a.id }), t.confirmReleaseText, t.confirmReleaseButton)}>
                  {t.releaseButton}
                </Button>
              </div>
            ))}
            {project && <ActivityForm key={project} disabled={off} onOpen={(id, title) => run('activity', { project, id, title })} />}
          </FieldSet>

          {project && (
            <FieldSet className="gap-1">
              <FieldLegend data-section-title className={LEGEND}><Caps>{t.project}</Caps></FieldLegend>
              <Button type="button" size="xs" variant="outline" className="self-start" disabled={off} onClick={() => ask(t.confirmDeleteProject(project), () => void run('delete-project', { project }))}>
                {t.deleteProject}
              </Button>
            </FieldSet>
          )}

          {/* Always in the tree: an answer appearing in an empty live region is announced */}
          <p role="status" data-testid="edit-result" className={result && !result.ok ? 'text-status-error' : 'text-muted-foreground'} title={result?.detail}>
            {result ? (result.ok ? t.saved : result.error) : ''}
          </p>
        </div>
      </SheetContent>
      <AlertDialog open={Boolean(confirm)} onOpenChange={(o) => !o && setConfirm(undefined)}>
        <AlertDialogContent className="w-[300px] gap-3 p-3">
          <AlertDialogHeader>
            <AlertDialogTitle className="text-sm">{confirm?.title}</AlertDialogTitle>
            <AlertDialogDescription className="text-[11px]">{confirm?.text}</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{t.cancel}</AlertDialogCancel>
            <AlertDialogAction className="bg-destructive text-white hover:bg-destructive-hover" onClick={() => (confirm?.run(), setConfirm(undefined))}>{confirm?.action}</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </Sheet>
  )
}

function ServiceForm({ services, current, disabled, onPick, onSave, onDelete }: {
  services: Snapshot['services']
  current: Snapshot['services'][number]
  disabled: boolean
  onPick: (key: string) => void
  onSave: (params: EditParams['service']) => Promise<boolean>
  onDelete: () => void
}) {
  const [title, setTitle] = useState(current.title)
  const [port, setPort] = useState(String(current.port))
  const portNumber = Number(port)
  const portOk = /^\d+$/.test(port) && portNumber >= 1 && portNumber <= 65535
  // Only what changed is sent; nothing changed — nothing to save
  const changed = {
    title: title.trim() !== current.title && title.trim() !== '' ? title.trim() : undefined,
    port: portOk && portNumber !== current.port ? portNumber : undefined,
  }
  const canSave = portOk && (changed.title !== undefined || changed.port !== undefined)
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (canSave) void onSave({ key: current.key, ...changed })
  }
  return (
    <form onSubmit={submit} aria-label={strings.edit.service}>
      <FieldSet className="gap-1">
        <FieldLegend data-section-title className={LEGEND}><Caps>{strings.edit.service}</Caps></FieldLegend>
        <FieldGroup className="gap-2">
          <Field className="gap-1">
            <FieldLabel htmlFor="edit-service" className="sr-only">{strings.edit.service}</FieldLabel>
            <Select value={current.key} onValueChange={onPick}>
              <SelectTrigger id="edit-service" className={`w-full ${INPUT}`}><SelectValue /></SelectTrigger>
              <SelectContent>
                {services.map((s) => <SelectItem key={s.key} value={s.key} className="font-mono text-[11px]">{s.port} {s.key}</SelectItem>)}
              </SelectContent>
            </Select>
          </Field>
          <Field className="gap-1">
            <FieldLabel htmlFor="edit-title">{strings.edit.serviceTitle}</FieldLabel>
            <Input id="edit-title" value={title} onChange={(e) => setTitle(e.target.value)} className={`${INPUT} font-sans`} />
          </Field>
          <Field className="gap-1" data-invalid={!portOk || undefined}>
            <FieldLabel htmlFor="edit-port">{strings.edit.port}</FieldLabel>
            <Input id="edit-port" inputMode="numeric" value={port} aria-invalid={!portOk || undefined} onChange={(e) => setPort(e.target.value)} className={`${INPUT} w-[8ch]`} />
            {!portOk && <FieldDescription className="text-[10px] text-status-error">{strings.edit.portInvalid}</FieldDescription>}
          </Field>
          <div className="flex gap-2">
            <Button type="submit" size="xs" disabled={disabled || !canSave}>{strings.edit.save}</Button>
            <Button type="button" size="xs" variant="outline" disabled={disabled} onClick={onDelete}>{strings.edit.deleteService}</Button>
          </div>
        </FieldGroup>
      </FieldSet>
    </form>
  )
}

function ActivityForm({ disabled, onOpen }: { disabled: boolean; onOpen: (id: string, title: string) => Promise<boolean> }) {
  const [id, setId] = useState('')
  const [title, setTitle] = useState('')
  const idOk = /^[a-z0-9]+(-[a-z0-9]+)*$/.test(id)
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (!idOk || !title.trim()) return
    if (await onOpen(id, title.trim())) (setId(''), setTitle(''))
  }
  return (
    <form onSubmit={(e) => void submit(e)} aria-label={strings.edit.openActivity} className="mt-1">
      <FieldGroup className="gap-1">
        <p className="font-medium">{strings.edit.openActivity}</p>
        <Field orientation="horizontal" className="gap-1">
          <FieldLabel htmlFor="edit-activity-id" className="w-[5ch]">{strings.edit.activityId}</FieldLabel>
          <Input id="edit-activity-id" value={id} aria-invalid={(id !== '' && !idOk) || undefined} onChange={(e) => setId(e.target.value)} className={INPUT} />
        </Field>
        <FieldDescription className="text-[10px]">{strings.edit.activityIdHint}</FieldDescription>
        <Field orientation="horizontal" className="gap-1">
          <FieldLabel htmlFor="edit-activity-title" className="w-[5ch]">{strings.edit.activityTitle}</FieldLabel>
          <Input id="edit-activity-title" value={title} onChange={(e) => setTitle(e.target.value)} className={`${INPUT} font-sans`} />
        </Field>
        <Button type="submit" size="xs" variant="outline" className="self-start" disabled={disabled || !idOk || !title.trim()}>{strings.edit.openButton}</Button>
      </FieldGroup>
    </form>
  )
}
