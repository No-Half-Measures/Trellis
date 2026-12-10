<script setup>
import { COMMANDS } from "../../src/lib/commands";

const bound = Object.values(COMMANDS).filter((c) => c.keys.length > 0);
</script>

# Keyboard shortcuts

Change any of these, or give other commands a shortcut, under **Settings →
Keyboard shortcuts**.

<table>
  <thead>
    <tr><th>Command</th><th>Shortcut</th></tr>
  </thead>
  <tbody>
    <tr v-for="c in bound" :key="c.label">
      <td>{{ c.label }}</td>
      <td><template v-for="(k, i) in c.keys" :key="k"><template v-if="i"> or </template><kbd>{{ k }}</kbd></template></td>
    </tr>
  </tbody>
</table>

## Without a mouse

`Tab` moves between the parts of the window. Inside a list, use the arrow keys,
`Home` and `End`. The menu key or `Shift+F10` opens the menu of the selected
row, which also has everything that dragging does.

In a file's changes, the arrow keys go from change to change, `Space` selects a
line and `Shift+Space` a range.
