import unittest

from castle import shortest_way


class Castle(unittest.TestCase):
    def test_straight(self):
        self.assertEqual(shortest_way("@..!"), 3)

    def test_no_way(self):
        self.assertIsNone(shortest_way("@#!"))

    def test_key_on_the_way(self):
        self.assertEqual(shortest_way("@aA!"), 3)

    def test_back_with_the_key(self):
        self.assertEqual(shortest_way("a.@.A.!"), 8)

    def test_two_keys(self):
        self.assertEqual(shortest_way("""
            b.@.a
            ##A##
            ##B##
            ##!##"""), 11)

    def test_key_of_a_neighbour_does_not_help(self):
        self.assertIsNone(shortest_way("""
            #b#
            #@A!
            ###"""))

    def test_only_those_who_took_the_key_have_it(self):
        self.assertEqual(shortest_way("""
            #a###
            #@A.!
            #####"""), 5)


if __name__ == "__main__":
    unittest.main()
