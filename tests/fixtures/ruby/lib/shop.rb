# frozen_string_literal: true

require "shop/item"
require "shop/cart"

# A tiny shop.
module Shop
  VERSION = "0.1.0"
  API_TOKEN = "s3cr3t-value"

  # Builds a cart for a customer.
  def self.open(customer)
    Cart.new(customer)
  end
end
