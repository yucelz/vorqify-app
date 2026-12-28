"""Values with changes that can be taken back."""

GONE = object()     # a deleted name, inside a change


class Store:
    def __init__(self):
        self.values = {}
        self.changes = []       # the open ones, and the newest is the last

    def get(self, name, default=None):
        for change in reversed(self.changes):
            if name in change:
                return change[name]
        return self.values.get(name, default)

    def put(self, name, value):
        (self.changes[-1] if self.changes else self.values)[name] = value

    def delete(self, name):
        if self.changes:
            self.changes[-1][name] = GONE
        else:
            self.values.pop(name, None)

    def begin(self):
        self.changes.append({})

    def commit(self):
        """The change becomes a part of the one around it, or of the values."""
        done = self.changes.pop()
        for name, value in done.items():
            if value is GONE:
                self.delete(name)
            else:
                self.put(name, value)

    def roll_back(self):
        self.changes.pop()

    def names(self):
        found = set(self.values)
        for change in self.changes:
            found |= set(change)
        return sorted(found)
