-- SPDX-License-Identifier: GPL-3.0-or-later
-- Testbench for counter.vhd: ten clock edges after reset, then stop.
library ieee;
use ieee.std_logic_1164.all;

entity tb_counter is
end entity tb_counter;

architecture sim of tb_counter is
  signal clk : std_logic := '0';
  signal rst : std_logic := '1';
  signal en  : std_logic := '1';
  signal q   : std_logic_vector(3 downto 0);
begin
  dut : entity work.counter
    generic map (WIDTH => 4)
    port map (clk => clk, rst => rst, en => en, q => q);

  clk <= not clk after 5 ns when now < 120 ns else clk;

  stimulus : process
  begin
    wait for 12 ns;
    rst <= '0';
    wait for 100 ns;
    report "done";
    wait;
  end process;
end architecture sim;
