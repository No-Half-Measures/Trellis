# Undo

`Ctrl+Z` takes back the last Git action, and `Ctrl+Y` repeats it. The Undo
button's tooltip says what that is.

You can undo commits, checkouts, resets, merges, rebases, cherry-picks,
reverts, pulls, stash actions, discarded changes, and creating, renaming or
deleting branches and tags. The last 100 actions are kept, also after you
close Trellis.

Fetches, pushes and changes to remotes cannot be undone, because they involve
another computer.

If the repository has changed since, for example in a terminal, Trellis says
so and leaves it alone rather than overwrite something.
