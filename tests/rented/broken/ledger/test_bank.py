import unittest

from bank import Bank, NotEnough


class Payments(unittest.TestCase):
    def setUp(self):
        self.bank = Bank()
        self.bank.open("Ada", 100)
        self.bank.open("Ben", 50)

    def test_pay(self):
        self.bank.pay("Ada", "Ben", 30)
        self.assertEqual(self.bank.report(), {"Ada": 70, "Ben": 80})

    def test_not_enough(self):
        with self.assertRaises(NotEnough):
            self.bank.pay("Ben", "Ada", 60)
        self.assertEqual(self.bank.report(), {"Ada": 100, "Ben": 50})

    def test_all_or_none(self):
        with self.assertRaises(NotEnough):
            self.bank.pay_all([("Ada", "Ben", 100), ("Ada", "Ben", 1)])
        self.assertEqual(self.bank.report(), {"Ada": 100, "Ben": 50})

    def test_unknown_account(self):
        with self.assertRaises(KeyError):
            self.bank.pay("Ada", "Cem", 10)
        self.assertEqual(self.bank.report(), {"Ada": 100, "Ben": 50})
        self.bank.pay("Ada", "Ben", 10)
        self.assertEqual(self.bank.store.changes, [])

    def test_merge(self):
        self.bank.merge("Ben", "Ada")
        self.assertEqual(self.bank.report(), {"Ada": 150})

    def test_closed_inside_a_change(self):
        with self.bank.together():
            self.bank.close("Ben")
            self.assertEqual(self.bank.report(), {"Ada": 100})
            with self.assertRaises(KeyError):
                self.bank.balance("Ben")
        self.assertEqual(self.bank.report(), {"Ada": 100})


if __name__ == "__main__":
    unittest.main()
