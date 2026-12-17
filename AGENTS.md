# Bend repository conventions

- Keep product claims aligned with implemented behaviour. Label fictional artwork as concept content.
- Preserve the boundary between the everyday Bend workspace and Bend Lab.
- The frontend lives in `apps/desktop/src`; native commands and storage live in `apps/desktop/src-tauri/src`.
- Validate frontend input again in Rust. Never execute imported scripts or attach to a process simply because a UI item was selected.
- Preserve source files, lockfiles, shared instructions, documentation, and required attribution. Keep private agent data and credentials out of Git.
- Use focused Conventional Commits and describe actual tests in pull requests.
- Assign every Bend pull request to `stinoooo` and add relevant existing labels. Remove completed feature branches after merge.
