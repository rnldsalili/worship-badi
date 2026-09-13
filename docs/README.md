# Worship Badi documentation

Status: L01, L02 and the E01 editor refinement are implemented and ready for verification. The app provides persistent settings and an offline text-based song editor with search, slide splitting, and light/dark appearance. L03 onward remains planned. See [setup](../README.md) and [current editor evidence](testing/editor-refinement-verification.md).

Contributors and agents must follow the root [AGENTS.md](../AGENTS.md), including keeping affected documentation current in the same task.

[Product context](../PRODUCT.md) captures durable audience, purpose and constraints for design work. The detailed documents below define behavior and implementation sequencing.

Read in order:

1. [Product requirements](product/requirements.md)
2. [Zefania XML Bible design](product/bibles.md)
3. [Architecture](architecture/overview.md)
4. [Implemented settings contracts](architecture/settings.md)
5. [Implemented song contracts](architecture/songs.md)
6. [Editor, appearance and Effect contracts](architecture/editor-workflows.md)
7. [Task index](tasks/README.md)
8. [Manual verification guide](testing/manual-verification.md)

Tasks are sequential, reviewable application increments. Each includes manual acceptance steps. A task is not accepted merely because code exists or automated checks pass. Record checks as passed, failed, or not run; never imply that an unavailable display or Windows machine was tested.

The user subsequently authorized L01, L02 and E01 implementation. Planning documents do not authorize later milestones.
