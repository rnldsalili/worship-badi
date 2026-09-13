# Worship Badi documentation

Status: L01 and L02 are implemented and ready for verification. The app provides persistent settings and an offline multi-slide song editor with search. L03 onward remains planned. See [setup](../README.md) and [L02 evidence](testing/l02-verification.md).

Contributors and agents must follow the root [AGENTS.md](../AGENTS.md), including keeping affected documentation current in the same task.

[Product context](../PRODUCT.md) captures durable audience, purpose and constraints for design work. The detailed documents below define behavior and implementation sequencing.

Read in order:

1. [Product requirements](product/requirements.md)
2. [Zefania XML Bible design](product/bibles.md)
3. [Architecture](architecture/overview.md)
4. [Implemented settings contracts](architecture/settings.md)
5. [Implemented song contracts](architecture/songs.md)
6. [Task index](tasks/README.md)
7. [Manual verification guide](testing/manual-verification.md)

Tasks are sequential, reviewable application increments. Each includes manual acceptance steps. A task is not accepted merely because code exists or automated checks pass. Record checks as passed, failed, or not run; never imply that an unavailable display or Windows machine was tested.

The user subsequently authorized L01 and L02 implementation. Planning documents do not authorize later milestones.
