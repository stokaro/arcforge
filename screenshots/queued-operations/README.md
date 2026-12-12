# Two operations at once

Since #46 testing, extracting, converting and writing a new archive run
beside the archive window, as queued operations with threads of their own. Scene 120 of the native
capture shows two of them running at once: an extraction of the demo
archive moved to the background and a test of the same archive. The status
bar has the spinner and **2 Operations…**, which opens Activity; its tooltip
lists each operation with its state. The window's own worker is free, so
the list, the inspector and the previews still answer.

The scene comes after scene 113. It extracts everything from
`workspace-demo.zip` into a new folder under `operations` beside the
fixture, moves that extraction to the background as extracting again does,
and starts Test Archive. A gate of the native-capture build holds both jobs
before they read anything, so they stay in the Running state with no
measured progress ("Running…"). Scene 37 stops both before it starts; the
held extraction writes nothing.

The pictures come from the `native-gui-<target>` artifacts of a CI run with
the `ci-screenshots` label. They are added here once that run has passed.
