"""Solves linear equations with exact fractions."""
from fractions import Fraction


def reduce(rows, columns):
    """Brings the rows into steps. Returns them, the columns with a pivot, and the sign of the swaps."""
    rows = [[Fraction(value) for value in row] for row in rows]
    pivots, sign = [], 1
    for column in range(columns):
        top = len(pivots)
        found = next((i for i in range(top, len(rows)) if rows[i][column]), None)
        if found is None:
            continue
        rows[top], rows[found] = rows[found], rows[top]
        sign = -sign
        for i in range(top + 1, len(rows)):
            factor = rows[i][column] / rows[top][column]
            rows[i] = [a - factor * b for a, b in zip(rows[i], rows[top])]
        pivots.append(column)
    return rows, pivots, sign


def determinant(matrix):
    rows, pivots, sign = reduce(matrix, len(matrix))
    if len(pivots) < len(matrix):
        return Fraction(0)
    product = Fraction(sign)
    for i in range(len(rows)):
        product *= rows[i][i]
    return product


def solve(matrix, right):
    """The solution as a list. Unknowns that can be anything are 0. None if there is no solution."""
    count = len(matrix[0])
    rows, pivots, _ = reduce([[*row, value] for row, value in zip(matrix, right)], count)
    if any(row[count] for row in rows[count:]):
        return None
    solution = [Fraction(0)] * count
    for i, column in reversed(list(enumerate(pivots))):
        known = sum(rows[i][j] * solution[j] for j in range(column + 1, count))
        solution[column] = (rows[i][count] - known) / rows[i][column]
    return solution
