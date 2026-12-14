"""Shopping cart totals."""


def calculate_total(items):
    """items: list of (price, quantity). Return the total price."""
    total = 0
    for price, qty in items:
        total += price * qty
    return total


if __name__ == "__main__":
    cart = [(10, 2), (5, 1)]
    print(calculate_total(cart))
