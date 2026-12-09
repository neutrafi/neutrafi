# AI policy

AI tools are welcome in Neutrafi. Parts of the project itself are written with AI assistance. These rules keep AI-assisted work reviewable and correct.

## Code and pull requests

- **Disclose it.** Say in the pull request which tool you used and how much of the change it produced. The template has a section for this.
- **Understand every line.** You must be able to explain what the change does and how it fits the rest of the system without the tool's help. You are responsible for the change, not the tool.
- **Test it yourself.** Run the checks in CONTRIBUTING.md. Generated tests must test real behavior, not restate the implementation.
- **Real hardware is not optional.** Never claim device compatibility, latency or audio quality from AI output. Those claims need a measurement on the named hardware, as DEVICE_COMPATIBILITY.md describes.
- **Realtime code gets extra care.** Audio callbacks and DSP must follow REALTIME_AUDIO.md. Check generated code for allocations, locks and blocking calls on the audio thread.

## Issues and discussions

You may use AI to help write an issue or post, but a human must review and trim it before posting. Only report bugs you reproduced yourself. Do not paste unverified AI analysis as fact.

## Enforcement

Maintainers may close pull requests, issues or posts that ignore this policy, including large low-effort generated changes, without a detailed review.
