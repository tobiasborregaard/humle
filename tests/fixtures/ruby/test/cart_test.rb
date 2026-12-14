require_relative "../lib/shop"

cart = Shop.open("ada")
cart.add("tea", 3, qty: 2)
Shop::Cart.merge(cart, Shop::Cart.anonymous)
puts cart.total
