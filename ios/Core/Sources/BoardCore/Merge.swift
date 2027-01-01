/// What a note becomes when it was changed on both sides. See `protocol/README.md`, which the
/// board follows too.
func merge(base: Version?, here: Version, there: Version) -> Version {
    let later = here.note.updated > there.note.updated
    var result = there
    if let base {
        if here.note.done != base.note.done { result.note.done = here.note.done }
    } else if later {
        result.note.done = here.note.done
    }
    if case .list(let hereItems) = here.note.content, case .list(let thereItems) = there.note.content {
        let items = merge(base: base?.note.items ?? [], here: hereItems, there: thereItems)
        result.note.content = .list(items)
    } else {
        func same(_ a: Version, _ b: Version) -> Bool {
            a.note.content == b.note.content && a.picture == b.picture
        }
        let changedHere = base.map { !same($0, here) } ?? true
        let changedThere = base.map { !same($0, there) } ?? true
        if changedHere && (later || !changedThere) {
            result.note.content = here.note.content
            result.picture = here.picture
        }
    }
    if result != there {
        result.note.updated = max(here.note.updated, there.note.updated) + 1
    }
    return result
}

/// The text, and how many items up to this one have it.
struct ItemKey: Hashable {
    var text: String
    var count: Int

    static func all(_ items: [Item]) -> [(key: ItemKey, done: Bool)] {
        var seen: [String: Int] = [:]
        return items.map { item in
            seen[item.text, default: 0] += 1
            return (ItemKey(text: item.text, count: seen[item.text]!), item.done)
        }
    }

    static func lookup(_ items: [Item]) -> [ItemKey: Bool] {
        Dictionary(uniqueKeysWithValues: all(items).map { ($0.key, $0.done) })
    }
}

private func merge(base: [Item], here: [Item], there: [Item]) -> [Item] {
    let before = ItemKey.lookup(base)
    let now = ItemKey.lookup(here)
    var result: [Item] = []
    for (key, done) in ItemKey.all(there) {
        switch (before[key], now[key]) {
        case (_?, nil): break // Removed here.
        case (let before?, let now?) where now != before: result.append(Item(text: key.text, done: now))
        case (nil, let now?): result.append(Item(text: key.text, done: now || done))
        default: result.append(Item(text: key.text, done: done))
        }
    }
    let others = ItemKey.lookup(there)
    for (key, done) in ItemKey.all(here) where before[key] == nil && others[key] == nil {
        result.append(Item(text: key.text, done: done))
    }
    return result
}
