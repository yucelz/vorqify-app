import unittest
from fractions import Fraction

from equations import determinant, solve


class Equations(unittest.TestCase):
    def test_determinant(self):
        self.assertEqual(determinant([[2, 1], [1, 3]]), 5)
        self.assertEqual(determinant([[0, 1], [1, 0]]), -1)
        self.assertEqual(determinant([[0, 2, 1], [1, 0, 0], [0, 0, 3]]), -6)
        self.assertEqual(determinant([[1, 2, 3], [4, 5, 6], [7, 8, 10]]), -3)

    def test_no_determinant(self):
        self.assertEqual(determinant([[1, 2], [2, 4]]), 0)

    def test_one_solution(self):
        self.assertEqual(solve([[0, 2], [3, 1]], [4, 5]), [1, 2])
        self.assertEqual(solve([[2, 1], [1, 3]], [1, 1]), [Fraction(2, 5), Fraction(1, 5)])

    def test_free_unknown(self):
        self.assertEqual(solve([[1, 1, 1], [0, 0, 2]], [5, 4]), [3, 0, 2])

    def test_no_solution(self):
        self.assertIsNone(solve([[1, 1], [1, 1], [1, 1]], [1, 1, 2]))

    def test_no_solution_with_few_rows(self):
        self.assertIsNone(solve([[1, 2, 3], [2, 4, 6]], [1, 5]))


if __name__ == "__main__":
    unittest.main()
