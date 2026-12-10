# Applying the rebuilt H4 package

1. Extract the ZIP into a separate folder, not directly over the repository.
2. Ensure the repository checkout is clean and on `main`, synced to `origin/main`.
3. Run the included `apply_h4.ps1` and pass the repository path:

   `powershell -ExecutionPolicy Bypass -File .\apply_h4.ps1 -Repository C:\Users\bryan\Downloads\EXILE-OS`

The script fetches the recorded H4 source commit, applies only the reviewed H4 source paths using Git's three-way apply, adds the new H4 overlay files, and creates a new local branch from the exact rebuild baseline. It does not commit, push, merge, or alter `Kernel/`.

After application, review `git status` and `git diff`, then run the H4 tests and kernel builds. Commit and push only after those validations pass.
