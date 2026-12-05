// The login screen: a password or a login code from the server's log.

import { OrbitIcon } from "lucide-react";
import { useState, type FormEvent } from "react";
import { login } from "../client";
import { Button } from "../ui/button";
import { TextField } from "../ui/text-field";

export function Login() {
  const [secret, setSecret] = useState("");
  const [failed, setFailed] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setFailed(!(await login(secret)));
  }

  return (
    <main className="grid h-dvh place-items-center p-4">
      <form
        onSubmit={(e) => void submit(e)}
        className="flex w-full max-w-xs flex-col gap-4 rounded-xl border border-line bg-surface p-6"
      >
        <div className="flex items-center gap-2 font-semibold">
          <OrbitIcon aria-hidden="true" className="size-4 text-accent" />
          Orbiter
        </div>
        <TextField
          label="Password or login code"
          type="password"
          value={secret}
          onValueChange={setSecret}
          autoFocus
          required
        />
        {failed && <p className="-mt-2 text-danger">That didn't work. Check it and try again.</p>}
        <Button type="submit" variant="primary">
          Log in
        </Button>
        <p className="text-xs text-muted">
          The login code is in the server's log. Docker: <code>docker compose logs</code>.
        </p>
      </form>
    </main>
  );
}
