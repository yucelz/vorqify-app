"""The board of a game with falling blocks."""


def turn(shape):
    """The shape after a quarter turn to the right."""
    return [list(row) for row in zip(*shape)][::-1]


class Board:
    def __init__(self, width, height):
        self.width, self.height = width, height
        self.rows = [[0] * width for _ in range(height)]

    def fits(self, shape, x, y):
        """Places above the board are free, so a block can come in from there."""
        for dy, row in enumerate(shape):
            for dx, filled in enumerate(row):
                if not filled:
                    continue
                if not 0 <= x + dx < self.width or y + dy >= self.height:
                    return False
                if self.rows[y + dy][x + dx]:
                    return False
        return True

    def drop(self, shape, x):
        """Lets the block fall. Returns how many rows it completed, or None if the game is over."""
        y = -len(shape)
        while self.fits(shape, x, y + 1):
            y += 1
        if y < 0:
            return None
        for dy, row in enumerate(shape):
            for dx, filled in enumerate(row):
                if filled:
                    self.rows[y + dy][x + dx] = 1
        return self.clear()

    def clear(self):
        """Removes the full rows, and everything above them moves down."""
        cleared = 0
        for y in range(self.height - 1, -1, -1):
            if all(self.rows[y]):
                del self.rows[y]
                self.rows.insert(0, [0] * self.width)
                cleared += 1
        return cleared

    def __str__(self):
        return "\n".join("".join("#" if place else "." for place in row) for row in self.rows)
