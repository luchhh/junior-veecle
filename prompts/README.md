# Prompts

`system.md` is Junior's system prompt: a robot pet with its own wishes, and how it answers. It is compiled into the binary.

`tidy.md` is the prompt of the tidy-up, which turns the conversation into what Junior remembers (see "Memory" in `docs/ARCHITECTURE.md`). The tidy-up also gets `about.md`, so it knows who the user is.

`initiative.md` is what Junior can start on its own when nobody talked to it for a while. Each `##` is a kind of initiative, with its `weight` (how often, compared with the others), maybe `when` (only when Junior has something to talk about for it: `these_days`, `today`, `meeting_ended`), and its text. Each time, one kind is drawn among those that fit, not the same as last time, and the model only gets that one.

## Giving Junior its personality

Who Junior is and who it lives with comes from `~/.junior/about.md` on the robot. Junior reads it at startup, after `system.md`. The easiest start is to copy the example and make it yours:

```bash
mkdir -p ~/.junior
cp prompts/about.example.md ~/.junior/about.md
```

The example has two parts:

- **Who you are:** Junior's age, language and character. Change the traits and the example lines to get a different pet.
- **The people you live with:** a few lines about you. Junior also gets to know you through its memory, but this lets it know you from the start.

Describing what someone is like ("curious", "brave with change") works better than a list of facts: it gives Junior an idea of how to behave in any situation.

The file is optional. Without it, Junior is still a pet, just without a particular character, and it doesn't know who you are.

Some tips:

- Restart Junior after changing the file: `sudo systemctl restart junior`.
- The log shows whether Junior found it: `[OpenAI] private prompt loaded from …` or `[OpenAI] no private prompt at …`.
- To keep the file somewhere else, set `JUNIOR_ABOUT` to its path.
- If the robot is shared, `chmod 600 ~/.junior/about.md` keeps it readable only by your user.
