# Helping with Swoomo

Thank you! These help the most, and none of them needs any code.

## Tell us what does not work

Open Settings › About › Report a problem, copy the text, and paste it into [a new issue](https://github.com/abxDEV111/swoomo/issues/new?template=problem.yml). If Swoomo does not start, `swoomo report` prints the same text in a terminal.

The report has no names and no folders. Read it anyway before you send it, because everybody can see it at GitHub. Never attach a recording that shows something private.

It also helps to hear that everything works on a computer that is not in the list in the [README](README.md#where-it-runs).

## Improve a translation

Swoomo speaks six languages, and nobody who grew up with them has checked the texts yet. [Tell us the better words](https://github.com/abxDEV111/swoomo/issues/new?template=language.yml). You need no code for that.

If you prefer to change them yourself: every language has one file in [apps/desktop/src/words](apps/desktop/src/words), and its rules are at the top.

## Code

**Please ask before you start,** in [an issue](https://github.com/abxDEV111/swoomo/issues/new?template=idea.yml). Swoomo is made by very few people, with a plan for what comes next. A finished change that does not fit into it would be a pity for both sides.

When we have agreed on something:

- Read [how Swoomo works](docs/how-it-works.md) first.
- The [README](README.md#build-it-yourself) says how to build it. `scripts/check.sh` must pass.
- Your change comes under the licence of Swoomo, the GNU AGPL, version 3 or later. Write everything yourself, or say where it comes from and under which licence.
- A new text needs all six languages. Do your best, and say which ones you are not sure about.

## Security

If you find something that could harm people, please do not describe it in an issue, because everybody can read it. Open one that only says that you found something, and we will agree on a private way.
