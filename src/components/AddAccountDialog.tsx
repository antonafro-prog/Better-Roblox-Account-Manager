import { useState } from "react";
import { LogIn } from "lucide-react";
import { api } from "../api";
import { useAction } from "../store";
import { Button, Dialog, Field } from "./ui";

export function AddAccountDialog({ open, onClose, groups }: { open: boolean; onClose: () => void; groups: string[] }) {
  const run = useAction();
  const [cookie, setCookie] = useState("");
  const [alias, setAlias] = useState("");
  const [group, setGroup] = useState("");
  const [totp, setTotp] = useState("");
  const [busy, setBusy] = useState(false);

  function reset() {
    setCookie("");
    setAlias("");
    setGroup("");
    setTotp("");
  }

  async function signIn() {
    await run(() => api.openLogin(), "Sign in to Roblox in the new window. Mastermind adds the account when you finish.");
    onClose();
  }

  async function addByCookie() {
    setBusy(true);
    const a = await run(
      () => api.addAccount({ cookie, alias: alias || null, group: group || null, totpSecret: totp || null }),
      (acc) => `Added ${acc.alias || acc.username}`,
    );
    setBusy(false);
    if (a) {
      reset();
      onClose();
    }
  }

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Add an account"
      width="w-[540px]"
      footer={
        <>
          <Button variant="quiet" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!cookie.trim() || busy} onClick={addByCookie}>
            Add account
          </Button>
        </>
      }
    >
      <div className="rounded-md border border-line bg-bay p-4">
        <p className="text-ink">Sign in with Roblox</p>
        <p className="mt-1 mb-3 text-[13px] text-dim">
          Opens a private sign-in window. Your password goes straight to Roblox; Mastermind only keeps the session it creates,
          encrypted on this PC.
        </p>
        <Button variant="primary" icon={<LogIn size={15} />} onClick={signIn}>
          Open sign-in window
        </Button>
      </div>

      <p className="my-4 text-[13px] text-faint">Or paste a session cookie you already have.</p>

      <div className="flex flex-col gap-3.5">
        <Field label=".ROBLOSECURITY cookie">
          {(id) => (
            <textarea
              id={id}
              className="field h-20 resize-none font-[monospace] text-xs"
              spellCheck={false}
              placeholder="_|WARNING:-DO-NOT-SHARE-THIS…"
              value={cookie}
              onChange={(e) => setCookie(e.target.value)}
            />
          )}
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Nickname (optional)">
            {(id) => <input id={id} className="field" value={alias} onChange={(e) => setAlias(e.target.value)} />}
          </Field>
          <Field label="Group (optional)">
            {(id) => (
              <>
                <input id={id} className="field" list="group-options" value={group} onChange={(e) => setGroup(e.target.value)} />
                <datalist id="group-options">
                  {groups.map((g) => (
                    <option key={g} value={g} />
                  ))}
                </datalist>
              </>
            )}
          </Field>
        </div>
        <Field label="Authenticator secret (optional)" hint="The setup key or otpauth:// link from when you turned on authenticator 2-step verification. Used to fill in codes for you.">
          {(id) => (
            <input id={id} className="field" spellCheck={false} autoComplete="off" value={totp} onChange={(e) => setTotp(e.target.value)} />
          )}
        </Field>
      </div>
    </Dialog>
  );
}
