"""The shortest way through a castle with doors and keys.

The map has one letter for each place: `#` wall, `.` floor, `@` start, `!` goal,
`a` to `f` a key, and `A` to `F` the door that needs the key with the same letter.
Keys stay in the pocket, and a door may be used many times.
"""
from collections import deque

STEPS = ((0, 1), (1, 0), (0, -1), (-1, 0))


def find(rows, letter):
    for y, row in enumerate(rows):
        if letter in row:
            return row.index(letter), y
    raise ValueError(f"the map has no {letter}")


def is_open(place, keys):
    if place == "#":
        return False
    return not place.isupper() or place.lower() in keys


def shortest_way(text):
    """The number of steps from the start to the goal, or None if there is no way."""
    rows = text.split()
    start = find(rows, "@")
    waiting = deque([(start, frozenset(), 0)])
    seen = {start}
    while waiting:
        (x, y), keys, steps = waiting.popleft()
        if rows[y][x] == "!":
            return steps
        for dx, dy in STEPS:
            nx, ny = x + dx, y + dy
            if not (0 <= ny < len(rows) and 0 <= nx < len(rows[ny])):
                continue
            place = rows[ny][nx]
            if (nx, ny) in seen or not is_open(place, keys):
                continue
            seen.add((nx, ny))
            if place.islower():
                keys = keys | {place}
            waiting.append(((nx, ny), keys, steps + 1))
    return None
