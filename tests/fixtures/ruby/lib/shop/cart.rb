# frozen_string_literal: true

require_relative "item"

module Shop
  # Holds items until checkout.
  class Cart
    attr_reader :customer, :items
    attr_accessor :coupon

    MAX_ITEMS = 50

    class << self
      # An empty cart nobody owns.
      def anonymous
        new("guest")
      end
    end

    def initialize(customer, currency: "EUR")
      @customer = customer
      @currency = currency
      @items = []
    end

    # Adds an item; returns self.
    def add(name, price = 0, *tags, qty: 1)
      @items << Item.new(name, price * qty)
      self
    end

    def total
      items.sum(&:price)
    rescue NoMethodError
      0
    end

    def self.merge(a, b)
      a.items.concat(b.items)
      a
    end

    private

    def audit
      add("audit", 0)
    end
  end
end
