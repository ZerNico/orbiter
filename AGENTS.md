# Agents

- `pnpm check` must pass before committing. `README.md` has the layout and commands.
- Keep it simple: add a crate, package, tool or abstraction only when a feature needs it.
- The API contract is `crates/server/src/api/`; its TypeScript types in `apps/web/src/generated/` are
  written by `cargo test`, never by hand.
- UI components come from ui-sdk (`@ui-sdk/react`, beta). Before using it, read
  `apps/web/node_modules/@ui-sdk/react/docs/llms.txt` and the component's page under `docs/components/`.
  Styles are Tailwind classes on the parts, using the tokens in `apps/web/src/styles.css`.
