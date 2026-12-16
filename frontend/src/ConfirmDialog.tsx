import { useCallback, useEffect, useRef, useState } from "react";
import { Button } from "./components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "./components/ui/dialog";

export interface ConfirmOptions {
  title: string;
  description?: string;
  confirmLabel?: string;
  cancelLabel?: string;
  destructive?: boolean;
}

interface PendingConfirm {
  title: string;
  description: string;
  confirmLabel: string;
  cancelLabel: string;
  destructive: boolean;
}

/**
 * Promise-based replacement for window.confirm().
 *
 * Usage:
 *   const { confirm, dialog } = useConfirmDialog();
 *   if (!(await confirm({ title: "Delete?", destructive: true }))) return;
 *   // render {dialog} once in the component tree
 */
export function useConfirmDialog() {
  const [pending, setPending] = useState<PendingConfirm | null>(null);
  const resolverRef = useRef<((ok: boolean) => void) | null>(null);

  const settle = useCallback((ok: boolean) => {
    const resolve = resolverRef.current;
    resolverRef.current = null;
    setPending(null);
    resolve?.(ok);
  }, []);

  const confirm = useCallback(
    (options: ConfirmOptions) =>
      new Promise<boolean>((resolve) => {
        resolverRef.current = resolve;
        setPending({
          title: options.title,
          description: options.description ?? "Please confirm this action.",
          confirmLabel: options.confirmLabel ?? "Confirm",
          cancelLabel: options.cancelLabel ?? "Cancel",
          destructive: options.destructive ?? false,
        });
      }),
    [],
  );

  useEffect(
    () => () => {
      resolverRef.current?.(false);
      resolverRef.current = null;
    },
    [],
  );

  const dialog = (
    <Dialog
      open={pending !== null}
      onOpenChange={(open) => {
        if (!open) settle(false);
      }}
    >
      <DialogContent className="confirm-dialog">
        <DialogTitle className="confirm-dialog-title" style={{ textWrap: "balance" }}>{pending?.title ?? "Confirm"}</DialogTitle>
        <DialogDescription className="confirm-dialog-desc" style={{ overflowWrap: "anywhere" }}>{pending?.description ?? "Please confirm this action."}</DialogDescription>
        <div className="confirm-dialog-actions">
          <Button type="button" variant="ghost" autoFocus onClick={() => settle(false)}>
            {pending?.cancelLabel ?? "Cancel"}
          </Button>
          <Button type="button" variant={pending?.destructive ? "danger" : "primary"} onClick={() => settle(true)}>
            {pending?.confirmLabel ?? "Confirm"}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );

  return { confirm, dialog };
}
