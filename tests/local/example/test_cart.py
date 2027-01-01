import unittest

from cart import average, total


class TestCart(unittest.TestCase):
    def test_total(self):
        self.assertEqual(total([("tea", 3, 2), ("cup", 5, 1)]), 11)

    def test_average(self):
        self.assertEqual(average([2, 4]), 3)
        self.assertEqual(average([]), 0)
