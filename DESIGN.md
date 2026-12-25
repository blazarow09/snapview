# SnapView design

What shipped. Who it is for and why is in `PRODUCT.md`; pictures are in `docs/screenshots`.

**Character.** Fluent for Windows, quiet. The picture is the content and the interface recedes. Speed outranks looks: nothing here may delay the first frame, and opening, closing and changing pictures are never animated.

## Colour

Defined in `crates/app/src/theme.rs`. The chrome has no hue, because tinted greys change how the colours of a picture are judged.

| | Dark | Light |
|---|---|---|
| Canvas, behind the picture | `171717` | `e6e6e6` |
| Bars and panels | `202020` | `f3f3f3` |
| Menus and dialogs | `2c2c2c` | `fbfbfb` |
| Outline | `434343` | `d6d6d6` |
| Text | white | black 90 % |
| Secondary text | white 78 % | black 62 % |
| Disabled | white 36 % | black 36 % |
| Button, and hover | white 8 % | black 5 % |
| Pressed | white 4 % | black 3 % |
| Edges of fields, tick boxes, slider tracks | white 54 % | black 45 % |

- **One accent**, the user's Windows accent colour: its light shade in the dark theme, its deep shade in the light theme. It marks the primary action, the current selection and active state, nothing else. If a shade has less than 3:1 on the bars, blue is used (`60cdff`, `005fb8`).
- A primary button gets darker on hover and press, never paler, so its label stays readable.
- Selected text in a picture always uses the deep shade at 35 %, in both themes.
- **High contrast** uses only Windows' five system colours. Surfaces are told apart by lines instead of shades.
- **Contrast** is a unit test: 4.5:1 for text, 3:1 for icons and control edges, over both themes, several accents and two high contrast themes. A new colour pair belongs in `everything_stands_out_from_what_is_below`.

## Type, space and shape

Sizes and times are in `crates/app/src/ui/tokens.rs`.

- Segoe UI Variable: 12 caption, 14 body, 14 semibold for headings inside a panel, 20 semibold for titles. Numbers that change use tabular figures (`Text::Number`).
- Segoe Fluent Icons at 16, 10 for window buttons and chevrons, 40 for messages on the canvas.
- 4 px grid: 4 between controls of a group, 16 between groups, 24 inside dialogs.
- Bars 48 high, icon buttons 40 x 36, text buttons and fields 32 high.
- Corners: 4 for controls, 8 for menus, dialogs and floating cards.
- Long file names are shortened in the middle, so the ending and the number stay visible.

## Controls

Everything clickable is a `Control` with a `Look` (`crates/app/src/ui/control.rs`). Rest, hover, pressed, focus, disabled, active and busy are drawn there once. A new surface picks a look; it does not draw its own button.

- A button that opens a menu carries a chevron, for example "Save".
- The focus ring is 2 px and shows for keyboard use.
- Layout (`ui/layout.rs`, `ui/edit_layout.rs`) is pure and in DIPs. Painting and hit testing use the same result.

## Scan text

Extracting text is the main feature, so it is the only labelled button of the viewer, in the middle of the bottom bar, and it keeps its label at the smallest window size. It has no accent colour: a label is enough to be found, and a coloured button beside every picture would compete with it.

When a scan ends, the picture dims by 32 % and the found words lift out of it in 200 ms. This is the one authored moment. Words of a line share one shape with a little air around it. With a selection the button of the card reads "Copy text". Finding nothing says so.

## Small windows

Secondary things leave before the file name is cut.

- Below 700 wide the zoom slider goes; the zoom buttons and the zoom menu stay.
- Below 680 wide Print, Share and Open with move into "See more".
- The info panel keeps its title and folder link in place and scrolls between them.

## Motion

| What | Time |
|---|---|
| Press | 100 ms |
| Menu opens, fading and growing from 97 % at its button | 130 ms |
| Menu closes | 80 ms |
| Found text | 200 ms |
| Wait before a tooltip; its neighbours then follow at once | 600 ms |
| Wait before showing that something is busy | 200 ms |

Strong ease-out, interruptible, never for keyboard actions, and off when Windows' animation effects are off.

## Words

Plain and short, no em dashes. Buttons name their action. An error says what happened and offers a way on, such as "Choose another app". Sizes use "×", and facts are separated by space, not lines.

## Screen readers

`crates/app/src/app/accessible.rs` lists the visible controls and `crates/app/src/uia.rs` hands them to UI Automation. Both do nothing until a client asks, so startup is not affected. Each control has a name, role, position, enabled state and can be invoked. A control that has only an icon takes its name from its command.

Not covered: the values of sliders and fields as separate patterns (they are part of the name), the thumbnails of the filmstrip, found text and toasts.

## Checking a change

Debug builds accept `SNAPVIEW_THEME` (`dark`, `light`, `contrast`, `contrast-light`) and `SNAPVIEW_DPI`; release builds ignore both. Look at 100, 150 and 200 %, and at 520 x 380. `SNAPVIEW_TRACE` prints the startup times.
