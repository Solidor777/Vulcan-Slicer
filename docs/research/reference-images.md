# Reference images from the owner

Saved 2026-12-22. Other companies' screens, kept for study. We take ideas, not artwork. The image files stay on the owner's machine and are not in the public repository.

## Chitubox "Magic Support" (`images/chitubox-magic-support.png`)

Seen in the picture:

- A list of saved profiles, with buttons that look like new, download, import and export.
- Numbered steps run in order. Each has three choices: Support Parameter (Heavy, Middle), Auto Support Mode (+Suspend, +All) and Auto Support Type (Adaptive, Vertical).
- A "+" button under the steps, a "Merge Support" switch, then Apply and Cancel.

The owner says Chitubox fixes this at three stages. The "+" may add steps; the picture does not show whether it does.

What we take: saved profiles, steps in order, one card per step, a merge switch.
What we change: any number of rules, conditions the user sets, any support type per rule, and the result stays an editable step.

## Houdini network (`images/houdini-graph.png`)

Seen in the picture:

- Flow runs top to bottom. Inputs are dots on the top edge, outputs on the bottom edge.
- Small flat nodes with an icon. The name sits to the right, not inside.
- A second line of small text gives a useful fact: the file name on one node, "Coverage: 67.61%" on another.
- One output feeds two nodes, so a side check hangs off the main line.
- One node has a blue right edge and coloured rings round it. Inferred: the node being shown.
- One node has an outline. Inferred: the selected node.
- Some nodes have several inputs. Some have a small lock mark.

What we take: vertical flow, names beside nodes, the fact line (time, support count, volume, lost items), a strong mark on the shown step that differs from the selection outline, and switches on the node itself.

## Houdini scene level (`images/houdini-scene-level.png`)

Seen in the picture:

- Each node is a whole object ("Geometry"), not an operation.
- Two "Null" nodes, "Cave" and "Architecture", have many objects wired under them. Inferred: they hold no shape and act as groups, so moving one moves everything under it.
- One object stands alone with no parent.
- The type is in small grey text above the name.
- Nodes are coloured by kind: walls grey, tops purple, boulders blue, architecture green.
- Group nodes have their own shape, so they stand out.
- Every node has a green left edge and a blue right edge. Inferred: switches, the blue one for display.
- With many children, the wires cross names and names overlap each other.

What we take: a scene level above the step level, groups as parents, colours the user can set, a different shape for groups, type above name, switches on the node.
What we improve: automatic layout that keeps names clear, and folding a group into one node.
