# Session store rollout

We're replacing the in-memory session map with a persistent store so that a deploy no longer signs everyone out. The new store sits behind the existing `SessionStore` trait, so no calling code changes.

## Approach

Reads check the **new store first** and fall back to the old map. Writes go to both. Once the fallback
has been quiet for a full day, the old map is removed. See the [storage notes](notes.md) for how keys are laid out — or the [rollout](#rollout) below. 🚀 Emoji before this phrase must not shift it.

```rust
pub fn get(&self, id: &SessionId) -> Option<Session> {
    self.store.get(id)
        .or_else(|| {
            metrics::incr("session.fallback");
            self.legacy.get(id) // removed in step 4
        })
}
```

## Rollout

After staging has run clean overnight, we'll migrate all users at once during the Tuesday window. Rolling back means flipping one flag; sessions written since the switch stay valid because both stores hold them.

| Step | Change | Can undo |
|------|--------|----------|
| 1 | Write to both stores | Yes |
| 2 | Read from the new store | Yes |
| 3 | Remove the old map | No |

### Before we start

- [x] Add the fallback counter
- [x] Load test at twice the peak rate
- [ ] Agree who watches the dashboard on Tuesday

1. First, tell support.
2. Then post in the channel.
   - Include the dashboard link
   - Include the rollback steps

> If the fallback counter is above zero after a day, something is still writing to the old map. Find it before step 3.

> [!WARNING]
> Step 3 can't be undone without a restore.

![A chart](images/chart.svg)
