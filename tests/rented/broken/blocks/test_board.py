import unittest

from board import Board, turn

BAR = [[1, 1, 1, 1]]
L = [[1, 0],
     [1, 0],
     [1, 1]]


class Turning(unittest.TestCase):
    def test_right(self):
        self.assertEqual(turn(L), [[1, 1, 1], [1, 0, 0]])

    def test_four_times(self):
        self.assertEqual(turn(turn(turn(turn(L)))), L)


class Falling(unittest.TestCase):
    def test_bottom(self):
        board = Board(5, 3)
        self.assertEqual(board.drop(L, 1), 0)
        self.assertEqual(str(board), ".#...\n.#...\n.##..")

    def test_on_another_block(self):
        board = Board(4, 4)
        board.drop([[1, 1]], 0)
        board.drop([[1], [1]], 1)
        self.assertEqual(str(board), "....\n.#..\n.#..\n##..")

    def test_one_row(self):
        board = Board(4, 3)
        board.drop([[1]], 0)
        self.assertEqual(board.drop(BAR, 0), 1)
        self.assertEqual(str(board), "....\n....\n#...")

    def test_two_rows(self):
        board = Board(3, 4)
        board.drop([[1, 1], [1, 1]], 0)
        self.assertEqual(board.drop([[1], [1], [1]], 2), 2)
        self.assertEqual(str(board), "...\n...\n...\n..#")

    def test_over(self):
        board = Board(4, 2)
        self.assertEqual(board.drop([[1], [1]], 0), 0)
        self.assertIsNone(board.drop([[1], [1]], 0))
        self.assertEqual(str(board), "#...\n#...")


if __name__ == "__main__":
    unittest.main()
