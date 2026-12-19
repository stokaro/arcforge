# Links in a new archive's review

Scene 155 (`155-created-links-review`) shows how New Archive reviews a folder
that holds symbolic links (#867). The harness writes the folder `Linked Notes`
next to the other capture fixtures:

- `readme.txt`, 32 bytes of synthetic text;
- `latest`, a link to `readme.txt`;
- `hosts`, a link to the absolute path `/etc/hosts` on macOS and Linux, and
  to `C:\Windows\win.ini` on Windows, which the archive stores as
  `C:/Windows/win.ini`.

A link that cannot be made stops the run before the first scene, so the
scene never shows a review without links. On Windows, creating a symbolic
link needs an administrator or Developer Mode; GitHub's runners run as
administrator.

The scene starts from the clean `Agenda.txt.xz` that scene 94's Cancel
leaves. New Archive plans `Linked Notes` with the default ZIP settings. The
native warning dialog Review New ZIP Archive (Review new ZIP archive on
Windows) lists `Linked Notes/latest · Link to readme.txt` without a warning
and `Linked Notes/hosts · Link to /etc/hosts · absolute target`, and its
text says in full that the absolute link is stored as tar stores it and
that ArcForge's extraction does not create it. The actions are Choose
Destination, Add More Inputs, Options and Cancel. The observer cancels, so
nothing is written. The driver checks that no `Linked Notes.zip` exists,
that the folder still holds its file and links, and then removes the
folder, so that no link stays in the capture folder and Files in scene 79
lists that folder as before.

Not captured yet: the scene was added without access to a desktop session
that allows screen recording, so its macOS, Windows and Linux images need
the next CI capture run with the `ci-screenshots` label. A unit test
(`created_links_scene_reviews_both_links_and_warns_about_the_absolute_one`)
checks the scene's readiness record on macOS and Linux, and the driver's
validator is tested with records for each platform. Neither proves the
pixels.
