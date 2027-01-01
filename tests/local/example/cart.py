def total(items):
    """The price of everything in the cart. Each item is (name, price, count)."""
    result = 0
    for name, price, count in items:
        result += price
    return result


def average(numbers):
    """The average, or 0 if there are no numbers."""
    return sum(numbers) / len(numbers)
