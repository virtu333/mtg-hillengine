# Workspace roadmap

Things decided but not built yet. Newest first.

## Transcribe voice notes and draft the log from them (deferred 2026-12-13)

Dave's view: the easiest logging is talking out loud. Recording and playback per game and per match shipped first; transcription was deferred because it needs a paid API key.

Plan when it is picked up:

1. **Transcription.** On upload, send the audio to an OpenAI-compatible `/audio/transcriptions` endpoint and store the text on the voice note. One setting chooses the provider: OpenAI `gpt-4o-mini-transcribe` (about $0.003 a minute) or Groq `whisper-large-v3-turbo` (about $0.04 an hour). Pass the deck's card names as the `prompt` so card names are spelled right. Keep the audio when transcription fails.
2. **Draft the log.** One "talk through the match" recording fills the form: results and play/draw per game, a short note per game, takeaways, loss reasons from the team's list, opponent deck and name. Use Claude with structured output; nicknames are written out as full card names from our 75, so the card view picks them up. The person checks the form and saves; nothing is saved without them.
3. **Search.** Transcripts count in "In match notes" and the matchup notes when nobody typed a note for that game.

Settings it would add: `TRANSCRIBE_API_KEY`, `TRANSCRIBE_URL`, `TRANSCRIBE_MODEL`, `ANTHROPIC_API_KEY`. Without them the workspace keeps working as it does now.

## Other ideas from the 2026-12-13 interview

- Import the old Google Sheets logs (same columns as the CSV export).
- Weigh our matchup numbers against outside data (MTGO league results) with the noise made explicit, and simple metagame game theory for event picks. Dave thinks this may deserve its own thread.
