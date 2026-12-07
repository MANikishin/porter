import {
  AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent, AlertDialogDescription,
  AlertDialogFooter, AlertDialogHeader, AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { strings } from '@/lib/strings'

export interface StopTarget { title: string; port: number; command: string; cwd?: string; pid?: number; pgid?: number; container?: string }

export function StopDialog({ target, disabled, onCancel, onConfirm }: { target?: StopTarget; disabled: boolean; onCancel: () => void; onConfirm: () => void }) {
  // pgid неизвестен (держатель порта службы из реестра) — решает сервер по своему снимку, не обещаем лишнего
  const scope = target?.container
    ? strings.stop.scopeContainer
    : target?.pgid === undefined
      ? strings.stop.scopeUnknown(target?.pid)
      : target.pgid === target.pid ? strings.stop.scopeGroup(target.pgid) : strings.stop.scopeProcess(target.pid)
  return (
    <AlertDialog open={Boolean(target)} onOpenChange={(o) => !o && onCancel()}>
      <AlertDialogContent className="w-[300px] gap-3 p-3">
        <AlertDialogHeader>
          <AlertDialogTitle className="font-sans text-[13px] font-semibold">{strings.stop.title(target?.title ?? '')}</AlertDialogTitle>
          <AlertDialogDescription asChild>
            <dl className="grid grid-cols-[70px_1fr] gap-x-2 gap-y-0.5 text-left font-mono text-[11px] leading-4 text-muted-foreground [&_dd]:text-foreground">
              <dt>{strings.stop.port}</dt><dd>{target?.port}</dd>
              <dt>{strings.stop.command}</dt><dd className="break-all">{target?.command}</dd>
              {target?.container ? (
                <><dt>{strings.stop.container}</dt><dd className="break-all">{target.container}</dd></>
              ) : (
                <><dt>{strings.stop.folder}</dt><dd className="break-all">{target?.cwd ?? '—'}</dd>
                  <dt>{strings.stop.pidPgid}</dt><dd>{target?.pid ?? '—'} · {target?.pgid ?? '—'}</dd></>
              )}
              <dt>{strings.stop.signal}</dt><dd>{target?.container ? scope : strings.stop.signalChain(scope)}</dd>
            </dl>
          </AlertDialogDescription>
        </AlertDialogHeader>
        {target?.pid !== undefined && target.pgid !== undefined && target.pgid !== target.pid && (
          <p className="border border-dashed border-status-foreign p-2 text-[11px]">{strings.stop.notLeader}</p>
        )}
        <AlertDialogFooter>
          <AlertDialogCancel>{strings.stop.cancel}</AlertDialogCancel>
          <AlertDialogAction disabled={disabled} className="bg-destructive text-white hover:bg-destructive-hover" onClick={onConfirm}>{strings.stop.confirm}</AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
