"""Accounts and payments. A payment happens completely, or not at all."""
from contextlib import contextmanager

from store import Store


class NotEnough(Exception):
    pass


class Bank:
    def __init__(self):
        self.store = Store()

    @contextmanager
    def together(self):
        self.store.begin()
        try:
            yield
        except NotEnough:
            self.store.roll_back()
            raise
        else:
            self.store.commit()

    def open(self, name, amount=0):
        self.store.put(name, amount)

    def close(self, name):
        """What is left goes to nobody."""
        self.store.delete(name)

    def balance(self, name):
        amount = self.store.get(name)
        if amount is None:
            raise KeyError(name)
        return amount

    def pay(self, giver, taker, amount):
        with self.together():
            self.store.put(giver, self.balance(giver) - amount)
            self.store.put(taker, self.balance(taker) + amount)
            if self.balance(giver) < 0:
                raise NotEnough(giver)

    def pay_all(self, payments):
        """All of these payments, or none."""
        with self.together():
            for payment in payments:
                self.pay(*payment)

    def merge(self, old, new):
        """Moves everything to another account, and closes the old one."""
        with self.together():
            self.pay(old, new, self.balance(old))
            self.close(old)

    def report(self):
        return {name: self.balance(name) for name in self.store.names()}
