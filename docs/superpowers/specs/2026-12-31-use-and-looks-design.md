# Use and looks: design

Milestone 6 of `docs/PLAN.md`. Part 1, the themes, is designed here. Part 2 lists what the walk through the window settles, and part 3 what follows after it.

## 1. Themes

The owner's words: "theme editing, including a stock dark mode and light mode theme."

### What a person can do

- Choose a theme in Preferences, Appearance: "System", "Dark", "Light" and every theme of their own. "System" follows the computer and uses the two stock themes.
- Copy a theme, give it a name, and change its colours. Every change shows at once in the whole window.
- Rename and delete their own themes. The stock ones can be copied, not changed.
- Set one colour, or all of them, back to those of the stock theme it started from.
- See beside a colour when it is too close to its background to be read well.

### What a theme is

A theme has a name, the stock theme it starts from, and the colours that differ from it. A colour the theme does not name is that of the stock theme. So a theme made today still works when a later version adds a colour.

Each theme is one file in the `themes` folder beside the preferences. A theme can be handed on by copying its file. A file that cannot be read is left as it is and named in the window, as with other settings files.

Every colour has a role with a brief name. The roles stand in one table, in five groups:

| Group | Roles |
|---|---|
| Window | panel, field, button, chosen, text, weak text, focus, warning, error, step bar |
| Graph | canvas, node, node text, on, shown, allowed wire, port |
| 3D view | background, grid, model, selected, supports, cut face, pointer handle, X, Y, Z, measuring |
| Marks | the issue kinds, new, chosen, lost, paint, erase, face to lie on, stable, unstable, failed step |
| Scales | the five peel levels, the overhang scale, bottom and transition layers, plate contact, layer comparison, repaired pixels |

A value that several places share is one role: today the view's background is written three times and the green of a new thing five times.

### What a theme does not change

- **The pictures in a print file.** They keep fixed colours, so the same project gives the same file under every theme. Today they share constants with the 3D view; the two are parted.
- **The layer itself.** Black is uncured and white is cured: that is what the printer shows. The rulers, marks and lines round and over it follow the theme.
- **Colours a person gave to a model or a node.** They are part of the project.

### Marks that can be told apart

- Paint on a selected model is violet, no longer orange like the selection.
- An island is yellow, a dark one in the light theme, and "stable" of the balance mark is green: a fault and a good state no longer share a colour.
- A suction cup has one blue in every view.
- In both stock themes a text has a contrast of at least 4.5 to its background, and a mark at least 3 to the view's background (WCAG 2, already used for the focus outline). No colour reaches 3 both to a dark background and to the grey of a model, so a mark that is painted on a model differs from that grey by a measured colour distance instead (OKLab, at least 0.10). A test measures both over the table.
- Colour is never the only sign: every mark that has a meaning also has its name in a list, a legend or a hover text.

### Where it lives

- `vulcan-ui`: the table of roles, the two stock themes, reading and saving, and the editor. `theme.rs` grows into a folder.
- `vulcan-render`: takes its colours as an input (`Palette`) with each picture and holds none itself. Shader constants become uniforms.
- `vulcan-cmd`: the issue kinds, the model grey and the support blue lose their view colours. The fixed colours of the print pictures stay there.
- Commands `theme.choose`, `theme.copy`, `theme.rename`, `theme.delete`, `theme.set_colour` and `theme.reset`, and the function `read_themes`, so that a script can do all of it too.

### Left out

- Fonts, sizes and spacing. Nobody asked for them.
- A picker for themes from the internet.

## 2. Use

An agent that had never seen the program went from a model to a print file with nothing but the window, and then through its tools and menus. It found 34 points. The mends below are sorted by what the fault costs a person. The points listed in `docs/PLAN.md` under "Use" are built with them.

### A resin that can print

A newcomer made a resin, was told that it was saved, and could not save a print with it. This is the only fault that ended the way to a print file.

- "New resin" asks two things: a name, and what to start from. The choices are a resin at hand, a print file, or start values for this printer. Start values come from open profiles, with their source, and are marked "start values, not tested" until the person changes or confirms them. No box begins empty.
- The window opens on the printer in use.
- A resin that lacks values says so in the resin list, and names all of them at once, never one after the other.
- "Fill in" goes to the first missing box: it opens its section, scrolls to it and puts the cursor in it.
- Values changed in Preview show as one line at the top of the settings, "3 changes", with "Save to resin" and "Undo".
- A new project keeps the resin as it keeps the printer. Where no resin is chosen, the message carries a "Choose resin" button.

### One place that says what is wrong

- The Problems tab joins the Issues tab. One list holds what can spoil the print and what keeps a step from working. Each row says what it is, not "1 issue".
- A model that is partly below the plate or outside the volume is a row in that list, with "Drop to plate" or "Move inside".
- After Rotate or Scale a model that stood on the plate stands on it again. A switch "Keep on plate" beside the number boxes turns this off; it starts switched on.
- A pull over the printer's limit is amber in the Summary, with the limit beside it.
- After "Add supports" the list says first what is left that matters: strong issues stand on top, and overhangs under 1 mm² are folded into one row.

### Tools that can be started and left

- Escape leaves any tool step by step: first the point or plane just set, then the tool. The status line names it: "Escape: back".
- Cut hides nothing until a plane is set. The two sides carry A and B in the view and in the choice.
- Paint asks what to paint before the first stroke; its bar begins with "Skin" or "Supports".
- Rotate and Move with nothing chosen say "Choose a model first."
- A tool of Prepare ends when Preview opens.
- Scale shows the size in millimetres beside the percentage.
- Dragging on empty ground draws a selection box. The status line names the buttons that turn and move the view.
- A drain hole is marked where it was clicked, also on a solid model.

### Things any person tries

- Ctrl+C, Ctrl+V and Ctrl+X work on models, and in the graph on steps.
- Find lists each command of the menus, also one that cannot run now, with its reason. It says "Nothing found" when that is so.
- The two kinds of saving have two names: "Save" for the project, "Save print" for the print file.
- Both right-click menus of a model hold the same entries.
- The Object menu has no submenu named "Object". Its groups are Place, Shape, Support and Group.
- An import is framed in the view.

### What is seen first

- Preview opens at the middle layer, not at the last, which is often a single dot.
- The window has a smallest size at which nothing overlaps, 900 by 600 points. At that size each step still shows its name; the time gives way first.
- The view's bar keeps "Cross-section", "Look", "Colours" and "Show" in one place, whatever the tool.
- The bar of the chosen issue can be closed and goes when nothing is chosen.
- The text of a chosen row is as readable as that of the others.
- The printer list writes the maker before every name.
- Every short name has a hover text. A test reads the table of texts and names each control without one.

### Left as it is

| Seen | Why it stays |
|---|---|
| Two "Place" steps once a model has supports | The first turns the model before its supports are made, the second moves it with them. Joined, each move would make all supports anew. They get two names instead: "Tilt and size" and "Position". |

## 3. The graph and speed

Template a step, copy and paste steps and folded nodes, and a view that stays smooth while slicing, as `docs/PLAN.md` says. A pasted step keeps its settings and the wires between the copied steps; a wire to a step that was not copied is taken from the step it is pasted after.

## Decisions

| Decision | Why | Instead of |
|---|---|---|
| Print pictures keep fixed colours | the same project must give the same file | one palette for everything |
| A theme holds only what differs from its stock theme | later roles need no change to saved themes | a full copy |
| Stock themes cannot be changed | there is always a way back | editable stock themes |
| Problems and Issues become one list | two lists with like names were not told apart | better names for two lists |
| Start values for a new resin, marked as untested | an empty form ends in a file that cannot be saved | empty boxes |
| The layer picture stays black and white | it is what the printer shows | an inverted picture in the light theme |
