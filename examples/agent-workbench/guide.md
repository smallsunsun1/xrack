# XRack Agent Workbench

Agent Workbench is a native XRack client for Codex. Choose a workspace, send a prompt, follow streamed output and stop or resume a turn. The Rust host manages local sessions and project state.

Run from the repository root with a signed-in Codex CLI on your PATH. To select another executable, pass `--codex /absolute/path/to/codex`.

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //examples/agent-workbench:agent_workbench -- \
  --workspace "$PWD"
```

Add a directory to the folder button on the right side of the sidebar item selector. The last 32 projects are saved in `xrack-workbench/projects.json` of the Codex main directory, and can still be selected after the application restarts. Clicking **All projects** allows you to expand projects and browse sessions within the same tree structure. When expanded, the history of the project is loaded as needed, showing the known working tree, pinned items, and active status. You can also load the next page within the group. Only by selecting a session can you switch to the working directory. Clicking **Current project** allows you to use the search and archive views. When switching back to the project in the same window, the previously opened session, drafts, and attachments will be restored.

In the **All projects** view, enter keywords to search for registered items and sessions with known worktrees. The results include the names of the items. You can switch the search range using **Archived**, and continue to load the next page. Clearing the input will return to the project tree. Press Command/Control+K to focus on the search box in the current sidebar view. The command panel, represented by **Search all projects**, allows for cross-project searches.

In the session list of the current project or cross-project search results, right-click on a session to rename, pin to the top, archive, or restore it. After focusing on a session, you can open the menu using Shift+F10. The sessions in the project tree can be accessed using **⋯** for these operations. The management operations only affect the selected session. The current working directory and drafts can continue to be used.

Click **New conversation** to start from the current working directory. After a restart, you can click the historical session to read back the messages. The next message will continue from the original Codex thread. The **More conversations** in the sidebar is used for page-by-page loading of the list, while the **Earlier messages** at the top of the dialog is used to scroll forward.

In the input area of a new session, you can select the execution location using **Local checkout**. After selecting **Use worktree** and the starting branch, the separation of the working tree is created only after sending the first message. The original drafts, attachments, and model selections will be used for this send. When choosing the same starting point as the current HEAD, you can include the tracked changes from the original directory. If there are changes to the source branch or the creation of the working tree fails, the input area will retain the draft state, allowing you to reselect a location and try again.

The `.codex/environments/*.toml` in the project root directory can provide an optional initialization script for the new working tree. After selecting the environment, the script will be displayed in the location dialog box. When sending the first message, the workbench creates the working tree and executes the previewed script, then sends the message to Codex. If the initialization fails, the draft will be retained, and you can view the output and retry in the same working tree. Before resending, the workbench will check whether the scripts to be executed are still consistent with the selected version.

The idle session can be switched between the local directory and the associated worktree through the **⋯ → Hand off session** button in the title bar. The separation worktree associated with this session will be created during the first local handover. After that, this worktree will continue to be used for subsequent sessions. The form displays the target directory, and you can choose to copy the unsubmitted, tracked changes. Git will check whether the patches can be applied. If conflicts arise, they can be resolved and the process can be retried. The same Codex session is used after the handover, and a new directory is used for subsequent sessions.

Place `.worktreeinclude` in the root directory of the repository. You can specify the local configuration required for the new working tree according to the syntax of Git's ignore rules. The matching files must be untracked files that are ignored by Git in the source directory. Ignored `AGENTS.override.md`s will be automatically included. This rule applies to new sessions, session branches, and independent working trees created during transitions. Paths corresponding to source symbolic links or existing files in the target will be skipped.

```gitignore
/.env.local
/config/*.local.json
!/config/private.local.json
```

During the current session, you can switch projects, read information from other sessions, or initiate another round of tasks. The sidebar will highlight **Running**, **Needs input**, and **Updated** after the background process is completed. Select the corresponding session to continue reading, answer questions, or stop the current round of tasks. If there are questions that need confirmation, you can click **Answer later** to temporarily hide the pop-up window.

Click the **Activity** button in the sidebar, or press Command/Control+Alt+U to view the cross-project sessions currently being tracked by the workspace. You can filter by sessions that need confirmation, have updates, or are still running. Press Command/Control+Alt+A to jump to the next session that needs confirmation. Use **Mark all as read** or Shift+Esc to clear the update flag for the local workspace. Tasks that are still running and issues that need confirmation will still be displayed.

The application package available on macOS starts the workbench, receiving system notifications. `agent_workbench_macos_bundle` is linked and signed by `rules_apple`. The following startup targets will open this application package, and the current working directory and Codex environment will be passed along with it.

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //examples/agent-workbench:agent_workbench_macos -- \
  --workspace "$PWD"
```

Generate a standard application archive using `bazel build --repo_env=CARGO_BAZEL_ISOLATED=false //examples/agent-workbench:agent_workbench_macos_bundle`. The target device accepts `--prepare-only`. The package can be unzipped, and the `.app` path can be obtained.

Open **Notification settings** from the activity page's **Notifications** or command panel. It is disabled by default. This feature allows for notifications only when the workstation is in the background, or always. The reminder can be set separately. The first usage point is **Allow notifications**, and macOS requests permissions. Notifications sent by the current instance will open the corresponding session.

After opening multiple sessions, you can use the forward and backward buttons in the title bar to browse the access records. This can also be triggered by Command/Control+[ or Command/Control+]. The access records include item switching. When returning to an earlier session, the draft, attachments, and reading positions of that session will be restored. When opening a new session or another item from a historical session, the new access path will start from the current position.

When multiple sessions are opened in the same window, a session tab will appear above the title. It supports switching between sessions, sorting by drag, and closing. Use **Ctrl+Tab** and **Ctrl+Shift+Tab** to switch between adjacent tabs. **Command/Control+W** closes the current tab and switches to the next session. **Command/Control+Shift+T** reopens the last closed tab. The closed sessions can still be opened from the sidebar, and the background tasks will continue to run.

When the workbench restarts, the opened tabs, original order, and last-selected sessions will be restored. Saved sessions will be restored using the Codex session ID. Untransmitted sessions will use the local draft archive. When `--workspace` is activated, the current view will open the specified directory first, and the tabs of other items will also be restored. Tab records are stored in `xrack-workbench/conversation-tabs.json`, which is the main directory of Codex.

Enter a keyword in the sidebar title, or press Command/Control+K to focus the search box. This will allow you to search for historical sessions in the current workspace. After opening a saved session, click on **Session operation (⋯) → Rename** in the title bar to modify its name. The new name will be saved by Codex, and can be used for searching after the application is restarted.

After opening a saved session, click **Session operation (⋯) → Pin it**, or press Command/Control+Alt+P to move it to the **Pin** section of the current project. Repeating this action will cancel the top-level listing. Top-level listings only affect the XRack workspace. Those saved in the Codex main directory are marked as `xrack-workbench/pins/`. When the session is restarted, the top-level listings will be read based on the session ID, eliminating the need to scroll through the history list. After the session is archived in the workspace, the top-level listings will be temporarily hidden. They will reappear when the session is resumed.

Both **Commands** and Command/Control+Shift+P can be used to open the command panel. Use the arrow keys to select the result, and press Enter to execute it. Command/Control+P can be used to search the current working directory by file name or path. Entering `counter.xr:7` will highlight the 7th line when opening the file. Files that are tracked in the Git workspace index but not ignored will be displayed. Other directories will be scanned using a file tree structure. The index can retain up to 50,000 paths, with a maximum of 60 results displayed at a time.

The appearance icon at the bottom of the sidebar and the **Change appearance** in the command panel can be switched to light or dark colors, or can follow the system's settings. You can also choose **Simplified Chinese** or **English**. The change takes effect immediately, and the current session and drafts will be preserved. The color scheme and interface language are stored in `xrack-workbench/appearance.txt` and `xrack-workbench/language.txt` in the Codex main directory, and will be used in subsequent launches. The default language is Simplified Chinese.

Click **Session operation (⋯) → Archive session** in the title bar of a saved session, and it can be moved to the **Archived** section of the sidebar. In this view, you can search for and read information about archived sessions from the current workspace. Click **Restore conversation** to move the session back to the active list, and you can continue sending messages on the same thread.

Click **Session operation (⋯) → Create branch** in the title bar to inherit the entire session, or only inherit the selected completed iteration. You can load earlier messages to select an earlier iteration. The archived session needs to be restored first.

Below the completed reply, click **Copy** to write the Markdown text into the system clipboard. The Markdown code within the block will be displayed separately. Click **Copy code** to copy the text within the block, while keeping any empty lines and indentation intact. The dialog search can also locate matching lines within the block. Click **Quote** to open the selection window, and then add the selected text to the current draft. For the last reply of a round, click **Fork here** to pre-select that round as the end point for the new session.

Commands and plans from completed turns collapse into **This round of activities**. Expand the summary to inspect each step. Prompts, replies and changes remain visible. Conversation search expands the matching activity and scrolls to the matching line of command output.

Choose **Edit** on an earlier user message to show the original prompt text. The modified text can be appended to the current draft. For the first prompt in a completed iteration, you can also choose **Create fork with draft**, allowing the branch to inherit the context from the previous iteration, with the modified text remaining in the input field of the new branch. The original conversation and its draft can be retrieved from the sidebar. Historical attachments can be re-added in the new draft.

The branch uses the current directory by default. If **Independent Git working tree** is checked, the workspace will create a detached worktree from the current HEAD, and the new session will run in that directory. If **Include tracked changes from the original worktree** is selected, the temporary directory and the workspace will have their changes copied to the new worktree. The maximum size of patches is 24 MiB. The worktree is stored in `xrack-workbench/worktrees` of the Codex main directory.

The title bar displays the current Git branch or the detached HEAD. The branch name can be used for searching and switching between local branches, as well as creating and entering a new branch from the current commit. The narrow window provides **Local Git branches** in the session menu. The branch selector will mark branches that are occupied by other working trees. Switching uses Git's normal checkout rules, and will abort any local changes (including ignored files) that may be overwritten. After a successful switch, the file tree, file preview, and change panel will be refreshed. The detached working tree supports **Create branch here**, making it easier to continue with commits, pushes, and creating PRs.

The workbench saves the lightweight index in `xrack-workbench/forks` of the Codex main directory. After restarting, you can retrieve branches that have not been continued, as well as find associated worktree sessions from the original project. The content of these sessions is saved by Codex.

The width of the sidebar separator can be adjusted by dragging it. The quick questions for blank pages will be filled in the draft section. Click **Send**, or submit by pressing Command/Control+Enter in the input field. When reading the previous messages, the streaming output will retain the current scroll position. Click **Jump to latest** above the input area, or scroll back to the bottom to continue following the output. After loading **Earlier messages**, it will remain at the original reading position.

When the window is narrow, **Files** and **Changes** will fill the entire workspace, making it easier to read the source code and differences. Click **Back to conversation** or press Esc in the panel to return to the original dialog and draft. When editing files or reviewing comments, you can temporarily hide the panel using **Back to conversation**. Resizing the window will restore the column layout, allowing you to continue viewing opened files and changes.

Click **Terminal**, or press Command/Control+J, to open the interactive local shell in the current working directory. Click **+** on the right side of the tab bar to create more terminals. You can sort them by dragging and dropping. Press Command+Option, or Control+Alt, and click `[`/`]` to switch tabs and focus the input. Each tab retains its own shell and output. You can return to the original tab group by switching the working directory.

The terminal receives keyboard input, paste, and window size through the system's PTY. It supports Ctrl+C, ANSI foreground color, and 1500 lines of history per label. Click **Previous page** or press Shift+PageUp to view the history. Click **Jump to bottom** to return to the real-time output. **Hide** retains all sessions, and the close button on the label ends the corresponding Shell. **Restart** only restarts the current label. The terminal runs with the current user's permissions.

Click **Quote output** in the terminal title bar to add the current visible page to the draft. When the selected text is selected, the button becomes **Quote selection**, which only attaches the selected content. The terminal attachment can be previewed or removed. It is saved as a draft and handed over to Codex when sending messages. A single item can retain up to 12 KiB at the end, and the preview will indicate the truncation.

Common commands can be defined in the `.xrack/actions.toml` of the current working directory. You can click the **Actions** in the terminal title bar, or select the **Run project action** in the command panel to view the parameters and directories to be executed. Clicking on the **Run** will create a PTY tab with a description of the operation. After completion, the output and exit status will be retained.

The same operation panel will also list the project root directory `.codex/environments/*.toml`'s `[[actions]]`. These operations use the current project root directory and support selecting commands based on the host platform.

```toml
[[action]]
id = "workbench-check"
name = "Workbench test"
argv = ["bazel", "test", "--repo_env=CARGO_BAZEL_ISOLATED=false", "//examples/agent-workbench:review_test"]
cwd = "."
```

The first item in `argv` is the program name. The remaining items are passed to the program as they are. `cwd` can be omitted. By default, the current working directory is used. After modifying the list, click on **Reload**.

Press Command/Control+F, or select **Find in conversation** from the command panel, to search for loaded text, plans, and command outputs. Matches will be highlighted and scroll to the corresponding row. Use Command/Control+G and Command/Control+Shift+G to move between matches. Press Esc to close the search bar. You can load **Earlier messages** in the search bar. New messages will be included in the current results.

The current model is displayed below the input area, and the inference settings are also shown below the wide window. Click the model button or press **Ctrl+Shift+M** to open the generation settings. Selecting **Conversation default** will use the Codex's settings. After specifying the model, you can choose the inference settings it supports. The selected parameters will be applied to the current round, and Codex will use them as the default values for subsequent rounds of the same session.

Type **/** into an empty input to search commands. Navigate with **↑ / ↓** and press **Enter** or click to run one. Press **Esc** to dismiss the list and keep the text. Commands include `/model`, `/plan`, `/review`, `/fork`, `/diff`, `/terminal` and `/find`. The list reflects the current session state. Drafts containing paths or message text follow the ordinary send path.

Click **Usage** in the input area to view the recent measurements and cumulative usage of the conversation reported by Codex. After receiving the context window size, the button will display the usage ratio of the most recent measurement. In an idle conversation, click on **Compact context** to initiate Codex native compression, and a completion marker will be displayed for the conversation.

When the local Codex provides a planning and execution mode, it can be switched in the generation settings. In the planning mode, clarifying questions can be answered item by item or skipped. The plan will also be displayed in real time during the conversation. Clicking on **Implement plan** will switch back to the execution mode, and the plan will be added to the draft. After confirming the draft, the process can continue in the same thread.

You can click the shortcut icon below the input box, or open **Send settings** from the command panel. You can send messages by pressing Command/Control+Enter, or use Enter to send single-line and multi-line messages. Shift+Enter can be used to move to the next line.

With an empty input, press **↑** to recall the previous prompt in this session. Use **↑ / ↓** to browse loaded history and Escape to restore the empty draft. Once you begin editing or attach a file, the arrow keys move the cursor.

The input area automatically saves the draft to the `xrack-workbench/drafts/composer-drafts.json` folder in the current Codex home directory. After exiting and resuming the session, you can continue editing. New sessions that have not been sent will also be restored in the sidebar of the corresponding project. The text and selected sections saved as drafts will retain their original content. Images and large files will remain in their original local paths. When attachments are moved or deleted, the input area will prompt for a new selection. Once the submission is confirmed by Codex, any sent drafts will be cleared.

During the task execution, you can set the default action to **Queue** or **Steer**. The main button and the Command/Control+Enter in the input box will execute the default action. The button next to it will execute another action, which is Command/Control+Shift+Enter. Queuing will wait until the current round ends. Additional messages will be sent to the current round. These two settings will be retained until the next start. Stopping the current round will retain the messages that need to be sent, which can be removed from the list or selected for sending. When opening an old session with pending messages, you can use **Resume queue** first.

In the queue above the input box, you can use **↑ / ↓** to adjust the sending order. Click **Edit** to modify the text of the message that is to be sent. The original attachments and skills will be retained, and the draft in the current input box will also be preserved. The structured text from other clients is available for read-only preview. If the message has been sent or modified during the editing process, the pop-up window will retain the text from this edit, making it easy to copy.

Choose **Attachments** in the input area to attach several files. Supported hosts also accept files dragged into the editor. Attachments stay with the draft and can be removed before sending. PNGs up to 4 MiB and 16 million pixels support thumbnails and a larger view. Codex receives images through its local image interface. A message accepts at most 8 attachments. Inline UTF-8 context is limited to 12 KiB per file and 24 KiB in total. Other files pass by path. Attachments work for ordinary, follow-up and queued submissions.

Enter `@` and some file names in the input box to search for files in the current workspace. Click the candidate or use the up and down arrow keys to select it, then press Enter to attach the file. After the attachment is added successfully, only the corresponding `@` query needs to be removed. Press Esc to hide the candidate and keep the draft.

Enter `$` and some names in the input box to view the skills that Codex recognizes and enables for the current working directory. Use the direction keys and Enter or click to select the skills. These skills will be added to the draft as removable items, and will be transmitted through the native skills of Codex when sending. The skills can be restored from the draft, or they can be queued or added to the message. The options for skills with the same name will display their respective file paths.

The plans and commands in the Codex report will appear in the dialogue in the order they are received. The updates to the plans will be kept on the same card. Multiple consecutive commands will be hidden by default, and the summary will show the total number of commands, as well as the number of commands that are in progress or have failed. To view the detailed output and exit status of individual commands, expand the list in the summary, and then click on each command to view its real-time output and exit status. When the dialogue search finds hidden output, the corresponding commands will automatically be expanded. After expansion, the pause feature will automatically follow, and up to 8 KiB of output can be previewed for each command.

If a report of changes from the Codex is received during a conversation, clicking on **Turn changes** in the message will allow you to view the file, the number of added or removed lines, and the diff for that report. The panel will be updated accordingly. Clicking on **View workspace** will switch to the current Git repository, where you can view the files that have been saved, those that have not been saved, and the newly added files. You can also open the changes in the workspace by clicking on **Changes** on the right side of the conversation title, or using Command/Control+Shift+D. When the window is narrow, you can hide the conversation sidebar.

For changes in the workspace, **All** is used by default. Using **Unstaged** or **Staged**, only the corresponding files and differences are displayed. If a file contains both cached and uncached content, it will appear in both views separately. After selecting a file, you can click **Stage file** or **Unstage** to update only the content of the selected file in the Git index. The panel will then refresh the file list and the number of items in each view.

After saving, you can click **Commit** in the change panel. A pop-up window will display the current branch or detached HEAD, as well as the files that need to be committed. Fill in the commit description and confirm it. The workspace will then re-check the branch and the staging area, and create a local commit using the project's existing Git submission process. If there are any changes in the staging area or if Git returns an error, a message will remain in the pop-up window, allowing you to read the information in the staging area before trying again.

To view the commits that will be pushed, as well as the remote and target branches, you can click the push icon in the panel or click **Push** after the submission is completed. You can use the existing upstream branch, or choose another remote branch and specify a new branch. When separating the HEAD, you need to specify the target branch. If there is a local branch, you can check the option to set the upstream branch. After confirmation by the workspace, a regular Git push will be executed. When the remote branch is ahead, Git will refuse any updates.

After the push is completed, you can click **Create PR**, or open the entry from the modification panel. The workspace uses the logged-in GitHub CLI (`gh`) to identify the source branch. It supports both the source repository and the target repository created via a fork. After filling in the target branch, title, and description, you can create a regular PR or a draft PR. If there are already open PRs for the same source branch and target, the existing link will be returned. When using GitHub Enterprise, the workspace uses the GitHub CLI to store credentials for this host.

In the ordinary text differences with line numbers, the title of each difference block is marked with **Stage hunk** or **Unstage hunk**. After changes in the Git difference, the panel will refresh and you will need to re-select the difference blocks. Newly added, deleted, renamed, binary files, and truncated differences can be processed using file-level operations.

For ordinary tracked text files, **Revert file** and **Revert hunk** are used to represent the uncommitted differences. First, review the patch displayed on the confirmation page, and then click **Confirm revert** to restore the selected range to the content in the Git index. The workspace checks the patches and disk files before writing. When there are changes in the differences, it is necessary to refresh and re-select the option.

Click **Split** in the difference title bar to compare the old version with the new one. Deleted and added items are aligned by difference blocks, with the unpaired side left blank. Clicking on any row number will move the annotation to that version. The block title follows the same temporary storage operation as the original difference block. Click **Unified** to switch back to the unified view with line numbers, and **Raw** allows you to view the complete patch. In the narrow window, parallel reviews will be displayed across the entire window.

Click **Find**, or press **Command/Control+F** when the review panel is in focus, to search for the current patch. The single-line text selected in the original text will be used as the initial query. Use **Enter**, **Shift+Enter**, or the arrow keys in the search bar to browse the matches. Switching between single-column, side-by-side views will land you on the same match. Press **Esc** to close the search.

The unstaged text differences and untracked text files in the working area will be displayed on the right side of the new line, represented by **Edit**. You can rewrite this line during review, or enter multiple lines. Click **Save to workspace** or press **Command/Control+S** to submit the file changes and refresh the patch. A comparison with the disk file will be performed before saving, and the editing draft will be preserved in case of conflicts.

Click **Compare revisions** to select a base branch or enter the SHA, label, and other Git commit references. The branch view compares the common ancestor with the current commit, while the commit view compares the selected commit with its first parent commit. The first commit will display its new additions. Click **View revision source** to open the Git file corresponding to the difference. Deleted files can be viewed from the old version. Inline comments will include the comparison range and commit ID. Click **View workspace** to return to the uncommitted changes.

Click the line number for a review comment. **Add to draft** will save this comment along with the file, line number, and source of the difference in the current message. You can also click on **Queue comment** to continue reviewing other lines or files. Click **N temporary comments** to review, edit, or remove the comment. Click **Add all to draft** to make adjustments before sending. The temporary comment is saved as a session draft. To view long lines or need to copy, click on **Raw** to switch to the selected difference text.

Click the **Files** icon on the right side of the title bar, or use Command/Control+Shift+E to open the file tree on the right. The directory is read when expanded, and keyboard navigation is supported. The selected files can be viewed in UTF-8 source code, Markdown, or PNG format with line numbers. You can also open the file in the current working tree by clicking **View source** at the head of the difference. When switching back to **Changes**, the original comments and difference positions will be retained. The preview only accesses files within the current working directory. A prompt will be displayed if the preview limit is exceeded.

To reply to and access the files listed in the plan, you can simply click them. Alternatively, you can use the Tab key to focus on the desired file and then press Enter. It supports inline code and Markdown links, such as `src/main.rs:42`, `src/main.rs:42:5`, or `src/main.rs#L42-L46`. The file panel will open at the referenced location and highlight the corresponding row. Clicking on **View from start** will take you back to the beginning of the file. The maximum number of lines that can be scanned is 8 MiB from the beginning of the file.

In the session title, file preview, or workspace diff, click the "Open With" icon to open the working directory or disk files using VS Code, Cursor, or the system file manager. When the file preview is opened from the dialog, the row and column positions will be passed to the editor. Check "Remember this project's open mode" to save the default settings, and the project's tree structure will also use this option. The settings will be saved in the `xrack-workbench/external-open.toml` directory of the Codex main directory.

The same file opened in the file tree, change panel, and dialog will share the same label. Each working directory within the same window retains its own label order, reference line, and scroll position. You can drag the label order, switch using the direction keys, or click the close button. Pressing Delete on the label will also close it. After closing the current file, you will switch to the next adjacent label. Clicking **Refresh** will reopen the directory and the current preview.

You can click **Edit** next to the preview title to open the text file. The file can contain UTF-8 data up to 1 MiB, including Markdown. You can also click **Save** or press Command/Control+S to save the file. Before saving, the system will compare the original file with the saved one, and the draft will be preserved if there are any external changes. The draft is stored within the current window, and a confirmation prompt will appear if any unsaved changes exist or if you close the workspace. Manual editing requires the current user's file access rights, and Codex's sandbox mode is controlled by separate startup parameters.

At the bottom of the file panel, clicking on **Attach file** allows you to add the current disk file to the draft of the conversation. This button is called **Attach file from disk** during editing. After selecting text in the source preview or editor, clicking on **Attach selection** will only include the selected content and the line numbers of the original file. Code that has not been saved will be displayed as **Draft section**. The rendered Markdown excerpt will include the selected display text. The selected text follows the same limitations on the number of attachments and text size. After adding it, it can still be removed from the input area, and will be sent to Codex only when necessary.

Initiate Codex code review through **Session operation (⋯) → Initiate code review** in the title bar, **Start review** in workspace changes, or Command/Control+Shift+R. You can review uncommitted changes, compare with local or remote tracking branches, or specify a Git commit. The review runs within the current session, with the input box remaining in draft mode. After completion, click **View report** in the dialog box, and select the file location in the review comments to view the corresponding source code segment in the current Git working tree. The report can also be viewed by reopening the session.

The example connects to the Codex App Server via stdio, and historical messages are stored by Codex. The dashboard restores messages and command outputs from the history, and the progress of the execution plan and the aggregate diff for each round are retained in the current window. By default, a read-only sandbox is used during startup. To allow Codex to edit files, add `--workspace-write` explicitly at the end of the startup command to use Codex's workspace to write to the sandbox. The current permissions are displayed below the input field. The control can display basic Markdown, and for Markdown that is temporarily incomplete or not supported, the original text is displayed.

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/agent-workbench:session_test \
  //examples/agent-workbench:review_test \
  //examples/agent-workbench:workbench_parity_test
```

The protocol reverts to using simulated server messages, and the UI uses the same `.xr` for comparing Rust AOT and MLIR interpreters.

For long dialogues, a rolling display is used. A total of 120 messages in a mix of Chinese and English are arranged using Markdown format. The time taken for each scenario, as well as the total time after adding the rolling display functionality, are counted. Comparisons are made using the same machine and font configuration before and after the implementation.

```sh
bazel test //examples/agent-workbench:workbench_render_test -c opt --nocache_test_results \
  --test_arg=--ignored --test_arg=--nocapture \
  --test_arg=long_transcript_scroll_benchmark --test_output=all
```

The GPU benchmark uses a 2x pixel ratio to draw into a offscreen texture. It measures pure scrolling and scrolling with updates to the last reply, reporting model updates, scene generation, layout, rendering submission, GPU latency, and p50 and p95 values for the entire frame. Adding `--test_env=XRACK_TRANSCRIPT_BENCH_LATEST=1` allows the streaming update phase to follow the latest replies, testing the situation where text within the viewport continues to change. `--test_env=XRACK_TRANSCRIPT_BENCH_ROUNDS=20` can be used to extend the runtime duration, facilitating the sampling of CPU call stacks.

Use `--test_env=XRACK_TRANSCRIPT_BENCH_ROWS=1024` to test longer session history. With `--test_env=XRACK_TRANSCRIPT_BENCH_WINDOW_ENTRY=1`, it will use the desktop-style frame cache and window rendering entry, and still be rendered to offscreen textures.

```sh
bazel test //examples/agent-workbench:workbench_render_test -c opt --nocache_test_results \
  --test_arg=--ignored --test_arg=--nocapture \
  --test_arg=transcript_gpu_benchmark --test_output=all
```

## UI modules and translations

`workbench.xr` is the entrance to the main window, where you can organize columns, component status, and the Rust host interface. The session header bar is located in `ui/header.xr`, while the search bar within the dialog and the welcome page are located in `ui/transcript.xr`. The history message editor and references are located in `ui/message_dialogs.xr`. The review report, confirmation to close the workspace, workspace tree settings, and the terminal also have their own component entrances. When adding a new module, add the source file to `WORKBENCH_SOURCES` in `BUILD.bazel`.

The entry loads the Fluent language package via `translations "i18n/catalog.toml"`. Each module uses `@tr("message-id")` to reference the same set of entries. Bazel integrates the Chinese-English language packages into the generated Rust code. The Rust session protocol conveys status information via `Status`. `workbench-status` displays connection, reply, stop, review, and compression status based on the current language. When adding interface text, `i18n/zh-CN.ftl` and `i18n/en-US.ftl` are also updated accordingly. The session text, project name, and output from external tools are displayed based on their source.


## Export screenshots

Save PNG files in an output directory, with the images being selected based on the test case names. Omitting the test case names will result in the export of all screenshots from the test. In Bazel testing, the relative output directory is located under `test.outputs`.

```sh
bazel test //examples/agent-workbench:workbench_render_test \
  --test_arg=renders_a_workspace_with_sessions_and_a_centered_transcript \
  --test_arg=--exact --test_env=XRACK_AGENT_SNAPSHOT_DIR=snapshots \
  --test_env=XRACK_AGENT_SNAPSHOT_CASE=file-tabs
```

You can also choose `history`, `attachment-preview`, or `terminal-preview` and other examples. Each diagram is named after the example name.
